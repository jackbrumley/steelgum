//! The supervisor's JSON-RPC relay between the coding agent and its worker.
//!
//! This holds the forwarding, initialize replay and worker swap rules. It
//! starts no processes: a [`Host`] runs the workers, so tests drive the relay
//! with fake worker streams.

use std::collections::VecDeque;
use std::path::PathBuf;

use anyhow::{Result, anyhow};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use steelgum_platform::error_chain::ErrorChain;

pub(super) const SERVER_TOOL: &str = "steelgum_server";
/// The `_meta` key under which a worker's initialize reply reports its build.
pub(super) const BUILD_META: &str = "steelgum/build";
const REPLAY_PREFIX: &str = "steelgum-supervisor-replay-";
/// Supported MCP versions whose tool results carry content only. Later
/// versions add the data as `structuredContent`.
const CONTENT_ONLY_PROTOCOL_VERSIONS: [&str; 1] = ["2025-03-26"];
const INTERNAL_ERROR: i64 = -32603;
const LIST_CHANGED: &[u8] = br#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#;

/// The Steelgum build a worker runs.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Engine {
    /// The supervisor's own executable file, which a rebuild replaces.
    Own,
    /// The debug build of another Steelgum worktree.
    Worktree(PathBuf),
}

/// The side effects the relay asks for.
pub(super) trait Host {
    fn to_client(&mut self, message: &[u8]) -> Result<()>;
    /// A failed write is logged by the relay. The worker's exit then fails
    /// the requests it held.
    fn to_worker(&mut self, message: &[u8]) -> Result<()>;
    /// Start a worker from `engine`, or from the current engine when `None`.
    /// On success the host stops the previous worker and returns the new
    /// worker's generation. On failure the previous worker keeps running.
    fn start_worker(&mut self, engine: Option<Engine>) -> Result<u64>;
    /// Fails while the person has turned agent access off.
    fn check_access(&self) -> Result<()>;
    /// The host's part of the `steelgum_server` report.
    fn report(&self) -> Value;
    fn log(&mut self, message: &str);
}

#[derive(Default)]
pub(super) struct Relay {
    worker: Option<Worker>,
    /// Why no worker runs, for requests that arrive meanwhile.
    down_reason: String,
    /// The client's accepted initialize request, replayed to each new worker.
    initialize: Option<Value>,
    /// The client's `notifications/initialized`, replayed after initialize.
    initialized: Option<Vec<u8>>,
    protocol: Option<String>,
    /// Client messages not yet sent, kept in arrival order.
    held: VecDeque<Held>,
    /// A worker change waiting for the current worker to go idle.
    swap: Option<Swap>,
    /// A new worker's replayed initialize awaiting its reply.
    replay: Option<Replay>,
    /// The worker's build, from its initialize reply.
    build: Value,
    restarts: u64,
}

struct Worker {
    generation: u64,
    /// Requests sent to this worker without a reply yet, oldest first.
    pending: Vec<Pending>,
    /// Whether the worker has written anything. One that exits before it
    /// answers is not restarted, so a broken build cannot loop.
    answered: bool,
}

struct Pending {
    key: String,
    id: Value,
    kind: Kind,
}

enum Kind {
    Initialize(Value),
    ToolsList,
    Other,
}

struct Held {
    raw: Vec<u8>,
    message: Option<Value>,
}

struct Swap {
    engine: Option<Engine>,
    /// The `steelgum_server` call that asked for this change.
    reply_to: Option<Value>,
}

struct Replay {
    key: String,
    reply_to: Option<Value>,
}

impl Relay {
    /// Start the first worker. If it cannot start, requests get an error
    /// until a rebuild or a `steelgum_server` switch starts one.
    pub(super) fn start(&mut self, host: &mut impl Host) -> Result<()> {
        self.launch(host, None, None)
    }

    pub(super) fn client_line(&mut self, host: &mut impl Host, raw: Vec<u8>) -> Result<()> {
        let message = serde_json::from_slice(&raw).ok();
        self.held.push_back(Held { raw, message });
        self.pump(host)
    }

    pub(super) fn worker_line(
        &mut self,
        host: &mut impl Host,
        generation: u64,
        raw: Vec<u8>,
    ) -> Result<()> {
        let Some(worker) = self.worker.as_mut().filter(|w| w.generation == generation) else {
            host.log("Ignored output from a replaced MCP worker");
            return Ok(());
        };
        worker.answered = true;
        let message: Option<Value> = serde_json::from_slice(&raw).ok();
        // Only a reply has an ID and no method. Notifications and lines that
        // are not JSON pass through unchanged.
        let Some((key, mut reply)) = message
            .filter(|message| message.get("method").is_none())
            .and_then(|message| Some((id_key(message.get("id")?), message)))
        else {
            return host.to_client(&raw);
        };
        if let Some(replay) = self.replay.take_if(|replay| replay.key == key) {
            return self.finish_replay(host, replay, reply);
        }
        let Some(index) = worker.pending.iter().position(|p| p.key == key) else {
            host.to_client(&raw)?;
            return self.pump(host);
        };
        let pending = worker.pending.remove(index);
        match pending.kind {
            Kind::Other => host.to_client(&raw)?,
            Kind::Initialize(request) => {
                if reply.get("result").is_some() {
                    self.accept_initialize(request, &mut reply["result"]);
                }
                host.to_client(&encode(&reply))?;
            }
            Kind::ToolsList => {
                if let Some(tools) = reply["result"]["tools"].as_array_mut() {
                    tools.push(server_tool());
                }
                host.to_client(&encode(&reply))?;
            }
        }
        self.maybe_swap(host)?;
        self.pump(host)
    }

    pub(super) fn worker_exited(
        &mut self,
        host: &mut impl Host,
        generation: u64,
        status: &str,
    ) -> Result<()> {
        let Some(worker) = self.worker.take_if(|w| w.generation == generation) else {
            return Ok(());
        };
        let replay = self.replay.take();
        let swap = self.swap.take();
        let restart = worker.answered;
        let reason = format!("The Steelgum MCP worker exited ({status})");
        host.log(&reason);
        let outcome = if restart {
            "Steelgum restarted it; send the request again."
        } else {
            "It had not answered anything, so Steelgum did not restart it. Rebuild Steelgum or call steelgum_server with another engine_worktree."
        };
        self.down_reason = format!("{reason}. {outcome}");
        for pending in worker.pending {
            let message = format!("{reason} while handling this request. {outcome}");
            host.to_client(&encode(&error(pending.id, INTERNAL_ERROR, &message)))?;
        }
        if let Some(id) = replay.and_then(|replay| replay.reply_to) {
            let failure = anyhow!("{reason} while starting. {outcome}");
            self.tool_reply(host, id, Err(failure))?;
        }
        match swap {
            // A rebuilt or chosen build replaces the worker anyway.
            Some(swap) => self.launch(host, swap.engine, swap.reply_to)?,
            None if restart => {
                self.restarts += 1;
                self.launch(host, None, None)?;
            }
            None => {}
        }
        self.pump(host)
    }

    /// Whether every client message has been sent and answered.
    pub(super) fn idle(&self) -> bool {
        self.held.is_empty()
            && self.replay.is_none()
            && self.worker.as_ref().is_none_or(|w| w.pending.is_empty())
    }

    /// The watched binary was rebuilt and has settled.
    pub(super) fn binary_changed(&mut self, host: &mut impl Host) -> Result<()> {
        if self.swap.is_none() {
            self.swap = Some(Swap {
                engine: None,
                reply_to: None,
            });
        }
        self.maybe_swap(host)?;
        self.pump(host)
    }

    /// Send held client messages while the worker can take them.
    fn pump(&mut self, host: &mut impl Host) -> Result<()> {
        while self.swap.is_none() && self.replay.is_none() {
            let Some(front) = self.held.front() else {
                break;
            };
            // Answer a server call in order: after the worker's earlier replies.
            if front.message.as_ref().is_some_and(is_server_call)
                && self.worker.as_ref().is_some_and(|w| !w.pending.is_empty())
            {
                break;
            }
            let Some(Held { raw, message }) = self.held.pop_front() else {
                break;
            };
            match message {
                Some(message) if is_server_call(&message) => self.server_call(host, message)?,
                message => self.forward(host, Held { raw, message })?,
            }
        }
        Ok(())
    }

    fn forward(&mut self, host: &mut impl Host, held: Held) -> Result<()> {
        let method = held
            .message
            .as_ref()
            .and_then(|message| message.get("method")?.as_str());
        let request = held.message.as_ref().and_then(|message| {
            let id = message.get("id")?.clone();
            Some((message, id, message.get("method")?.as_str()?))
        });
        let Some(worker) = self.worker.as_mut() else {
            if let Some((_, id, _)) = request {
                let message = format!(
                    "The Steelgum MCP worker is not running. {}",
                    self.down_reason
                );
                host.to_client(&encode(&error(id, INTERNAL_ERROR, &message)))?;
            }
            return Ok(());
        };
        match request {
            Some((message, id, method)) => {
                let kind = match method {
                    "initialize" => Kind::Initialize(message.clone()),
                    "tools/list" => Kind::ToolsList,
                    _ => Kind::Other,
                };
                worker.pending.push(Pending {
                    key: id_key(&id),
                    id,
                    kind,
                });
            }
            None if method == Some("notifications/initialized") => {
                self.initialized = Some(held.raw.clone());
            }
            None => {}
        }
        if let Err(failure) = host.to_worker(&held.raw) {
            host.log(&format!(
                "Could not write to the MCP worker: {}",
                ErrorChain(failure.as_ref())
            ));
        }
        Ok(())
    }

    fn accept_initialize(&mut self, request: Value, result: &mut Value) {
        self.initialize = Some(request);
        self.protocol = result["protocolVersion"].as_str().map(str::to_owned);
        self.build = worker_build(result);
        // The supervisor announces each worker change to the client.
        match result["capabilities"]["tools"].as_object_mut() {
            Some(tools) => {
                tools.insert("listChanged".into(), Value::Bool(true));
            }
            None => result["capabilities"]["tools"] = json!({"listChanged": true}),
        }
    }

    fn maybe_swap(&mut self, host: &mut impl Host) -> Result<()> {
        let busy = self.worker.as_ref().is_some_and(|w| !w.pending.is_empty());
        if busy || self.replay.is_some() {
            return Ok(());
        }
        match self.swap.take() {
            Some(swap) => self.launch(host, swap.engine, swap.reply_to),
            None => Ok(()),
        }
    }

    fn launch(
        &mut self,
        host: &mut impl Host,
        engine: Option<Engine>,
        reply_to: Option<Value>,
    ) -> Result<()> {
        let generation = match host.start_worker(engine) {
            Ok(generation) => generation,
            Err(failure) => {
                let failure = failure.context("Could not start a Steelgum MCP worker");
                host.log(&ErrorChain(failure.as_ref()).to_string());
                if self.worker.is_none() {
                    self.down_reason = ErrorChain(failure.as_ref()).to_string();
                }
                return match reply_to {
                    Some(id) => self.tool_reply(host, id, Err(failure)),
                    None => Ok(()),
                };
            }
        };
        self.worker = Some(Worker {
            generation,
            pending: Vec::new(),
            answered: false,
        });
        let Some(mut request) = self.initialize.clone() else {
            // The client has not initialized, so it has no tool list to refresh.
            return match reply_to {
                Some(id) => {
                    let report = self.report(host);
                    self.tool_reply(host, id, Ok(report))
                }
                None => Ok(()),
            };
        };
        let id = Value::String(format!("{REPLAY_PREFIX}{generation}"));
        self.replay = Some(Replay {
            key: id_key(&id),
            reply_to,
        });
        request["id"] = id;
        if let Err(failure) = host.to_worker(&encode(&request)) {
            host.log(&format!(
                "Could not replay initialize: {}",
                ErrorChain(failure.as_ref())
            ));
        }
        Ok(())
    }

    fn finish_replay(&mut self, host: &mut impl Host, replay: Replay, reply: Value) -> Result<()> {
        let accepted = match reply.get("result") {
            Some(result) => {
                self.build = worker_build(result);
                Ok(())
            }
            None => {
                let failure = anyhow!(
                    "The new Steelgum MCP worker refused the session's initialize request: {}",
                    reply["error"]
                );
                host.log(&ErrorChain(failure.as_ref()).to_string());
                Err(failure)
            }
        };
        if let Some(raw) = self.initialized.clone()
            && let Err(failure) = host.to_worker(&raw)
        {
            host.log(&format!(
                "Could not replay initialized: {}",
                ErrorChain(failure.as_ref())
            ));
        }
        if let Some(id) = replay.reply_to {
            let result = accepted.map(|()| self.report(host));
            self.tool_reply(host, id, result)?;
        }
        if self.initialized.is_some() {
            host.to_client(LIST_CHANGED)?;
        }
        self.maybe_swap(host)?;
        self.pump(host)
    }

    fn server_call(&mut self, host: &mut impl Host, message: Value) -> Result<()> {
        let id = message["id"].clone();
        if self.protocol.is_none() {
            let reply = error(id, -32002, "Initialize the Steelgum MCP session first");
            return host.to_client(&encode(&reply));
        }
        let mut arguments = match message["params"].get("arguments") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(arguments)) => arguments.clone(),
            Some(_) => {
                let reply = error(id, -32602, "Tool arguments must be an object");
                return host.to_client(&encode(&reply));
            }
        };
        if let Err(failure) = host.check_access() {
            return self.tool_reply(host, id, Err(failure));
        }
        // Every tool accepts `agent`. This call reports on the server rather
        // than acting on the project, so it is not logged as agent activity.
        if let Err(failure) = crate::agent_activity::take_agent(&mut arguments) {
            return self.tool_reply(host, id, Err(failure));
        }
        match parse_arguments(arguments) {
            Err(failure) => self.tool_reply(host, id, Err(failure)),
            Ok(None) => {
                let report = self.report(host);
                self.tool_reply(host, id, Ok(report))
            }
            Ok(Some(engine)) => {
                self.swap = Some(Swap {
                    engine: Some(engine),
                    reply_to: Some(id),
                });
                self.maybe_swap(host)
            }
        }
    }

    fn report(&self, host: &impl Host) -> Value {
        let mut report = host.report();
        report["mcp_protocol"] = json!(self.protocol);
        report["worker_restarts"] = json!(self.restarts);
        report["rebuild_waiting"] = json!(self.swap.is_some());
        match report["worker"].as_object_mut() {
            Some(worker) => {
                worker.insert("commit".into(), self.build["commit"].clone());
                worker.insert("version".into(), self.build["version"].clone());
                worker.insert(
                    "live_window_protocol".into(),
                    self.build["live_window_protocol"].clone(),
                );
            }
            None => report["worker_down_reason"] = json!(self.down_reason),
        }
        report
    }

    fn tool_reply(&self, host: &mut impl Host, id: Value, result: Result<Value>) -> Result<()> {
        let result = match result {
            Ok(data) => {
                let mut result = json!({"content": [{"type": "text", "text": data.to_string()}]});
                let content_only = self
                    .protocol
                    .as_deref()
                    .is_some_and(|version| CONTENT_ONLY_PROTOCOL_VERSIONS.contains(&version));
                if !content_only {
                    result["structuredContent"] = data;
                }
                result
            }
            Err(failure) => json!({
                "content": [{"type": "text", "text": ErrorChain(failure.as_ref()).to_string()}],
                "isError": true
            }),
        };
        host.to_client(&encode(
            &json!({"jsonrpc": "2.0", "id": id, "result": result}),
        ))
    }
}

/// The build a worker reports in its initialize reply. Builds older than
/// build reporting leave the commit null.
fn worker_build(result: &Value) -> Value {
    let build = &result["_meta"][BUILD_META];
    json!({
        "commit": build["commit"],
        "version": result["serverInfo"]["version"],
        "live_window_protocol": build["live_window_protocol"],
    })
}

fn is_server_call(message: &Value) -> bool {
    message["method"] == "tools/call"
        && message.get("id").is_some()
        && message["params"]["name"] == SERVER_TOOL
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerArgs {
    #[serde(default, deserialize_with = "present")]
    engine_worktree: Option<Option<PathBuf>>,
}

/// Distinguishes an explicit `null` from a missing field.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<PathBuf>>, D::Error> {
    Option::<PathBuf>::deserialize(deserializer).map(Some)
}

/// `None` reports; `Some` switches to the named engine.
fn parse_arguments(arguments: Map<String, Value>) -> Result<Option<Engine>> {
    let ServerArgs { engine_worktree } = serde_json::from_value(Value::Object(arguments))?;
    Ok(match engine_worktree {
        None => None,
        Some(None) => Some(Engine::Own),
        Some(Some(path)) => {
            anyhow::ensure!(
                path.is_absolute(),
                "engine_worktree must be an absolute path"
            );
            Some(Engine::Worktree(path))
        }
    })
}

pub(super) fn server_tool() -> Value {
    json!({
        "name": SERVER_TOOL,
        "description": "Report the Steelgum build that serves these tools: its binary, build time, Git commit, protocol versions and engine worktree. The server restarts its worker after a rebuild and announces the new tool list. Pass engine_worktree to serve the tools from another Steelgum worktree's debug build, or null to return to the configured binary.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "engine_worktree": {
                    "type": ["string", "null"],
                    "minLength": 1,
                    "description": "Absolute path of a Steelgum engine worktree whose apps/steelgum-gpui/target/debug build should serve the tools. It is not built: run `cargo dev --build-only` there first. Not the game checkout that steelgum_play's `worktree` chooses."
                },
                "agent": crate::agent_activity::agent_schema()
            }
        }
    })
}

fn id_key(id: &Value) -> String {
    id.to_string()
}

fn encode(message: &Value) -> Vec<u8> {
    // A Value's Display is its compact JSON text, which cannot fail.
    message.to_string().into_bytes()
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message}
    })
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;

//! The MCP worker: JSON-RPC over stdio, the tool list and the dispatch of
//! each tool call to the project tools or the open window.

mod results;

use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::{Map, Value, json};

use super::activity;
use super::client::query_live;
use super::editor_tools;
use super::project_tools::{self, ProjectContext};
use super::window_project;
use super::{MAX_REQUEST_BYTES, Request};
use crate::agent_activity;
use crate::settings::Settings;
use results::finish;
use steelgum_platform::error_chain::ErrorChain;

/// The MCP protocol versions Steelgum speaks, newest first. A client that
/// asks for another version is offered the newest, as MCP specifies.
const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const LATEST_PROTOCOL: &str = SUPPORTED_PROTOCOL_VERSIONS[0];

pub(crate) const ACCESS_OFF: &str = "Agent access is off. Turn on MCP tools in Steelgum under Settings → Agent Access, then call the tool again.";

pub(super) fn run(project: Option<PathBuf>) -> Result<()> {
    serve(
        io::stdin().lock(),
        io::stdout().lock(),
        |request| query_live(&request),
        Session {
            protocol: None,
            project: ProjectContext::new(project),
            settings: Settings::path().map_err(|error| ErrorChain(error.as_ref()).to_string()),
            activity: activity::server_session(),
        },
    )
}

fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    mut invoke: impl FnMut(Request) -> Result<Value>,
    mut session: Session,
) -> Result<()> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = (&mut input)
            .take(MAX_REQUEST_BYTES + 1)
            .read_until(b'\n', &mut line)?;
        if count == 0 {
            return Ok(());
        }
        if count as u64 > MAX_REQUEST_BYTES {
            write_message(
                &mut output,
                &error(Value::Null, -32600, "MCP message exceeds the size limit"),
            )?;
            return Ok(());
        }
        let response = match serde_json::from_slice(&line) {
            Ok(message) => session.handle(message, &mut invoke),
            Err(_) => Some(error(Value::Null, -32700, "Parse error")),
        };
        if let Some(response) = response {
            write_message(&mut output, &response)?;
        }
    }
}

fn write_message(output: &mut impl Write, response: &Value) -> Result<()> {
    serde_json::to_writer(&mut *output, response)?;
    output.write_all(b"\n")?;
    output.flush()?;
    Ok(())
}

struct Session {
    protocol: Option<&'static str>,
    project: ProjectContext,
    /// The editor's settings file, read on every call so the setting applies at once.
    settings: Result<PathBuf, String>,
    /// How this server names itself in the agent activity log.
    activity: agent_activity::Session,
}

impl Session {
    fn handle(
        &mut self,
        message: Value,
        invoke: &mut impl FnMut(Request) -> Result<Value>,
    ) -> Option<Value> {
        let valid_id = message
            .get("id")
            .is_none_or(|id| id.is_string() || id.as_i64().is_some() || id.as_u64().is_some());
        let method = message.get("method").and_then(Value::as_str);
        if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0")
            || !valid_id
            || method.is_none()
        {
            return Some(error(Value::Null, -32600, "Invalid request"));
        }
        // JSON-RPC notifications, including notifications/initialized, have no reply.
        let id = message.get("id")?.clone();
        let params = &message["params"];
        Some(match method? {
            "initialize" => self.initialize(id, params),
            "ping" => success(id, json!({})),
            "tools/list" | "tools/call" if self.protocol.is_none() => {
                error(id, -32002, "Initialize the Steelgum MCP session first")
            }
            "tools/list" => success(id, json!({"tools": tools()})),
            "tools/call" => self.call_tool(id, params, invoke),
            _ => error(id, -32601, "Method not found"),
        })
    }

    fn initialize(&mut self, id: Value, params: &Value) -> Value {
        if self.protocol.is_some() {
            return error(id, -32600, "Steelgum MCP is already initialized");
        }
        let Some(requested) = params["protocolVersion"].as_str() else {
            return error(id, -32602, "initialize requires a protocol version");
        };
        let protocol = match SUPPORTED_PROTOCOL_VERSIONS
            .into_iter()
            .find(|version| *version == requested)
        {
            Some(version) => version,
            None => LATEST_PROTOCOL,
        };
        self.protocol = Some(protocol);
        self.activity.client = activity::client_info(params);
        success(
            id,
            json!({
                "protocolVersion": protocol,
                "capabilities": {"tools": {}},
                "serverInfo": {
                    "name": "steelgum",
                    "version": env!("CARGO_PKG_VERSION")
                },
                "_meta": crate::mcp_supervisor::build_meta()
            }),
        )
    }

    fn call_tool(
        &self,
        id: Value,
        params: &Value,
        invoke: &mut impl FnMut(Request) -> Result<Value>,
    ) -> Value {
        let Some(name) = params["name"].as_str() else {
            return error(id, -32602, "tools/call requires a tool name");
        };
        let mut arguments = match params.get("arguments") {
            Some(Value::Object(arguments)) => arguments.clone(),
            None => Map::new(),
            Some(_) => return error(id, -32602, "Tool arguments must be an object"),
        };
        if let Err(failure) = self.check_access() {
            return success(id, finish(Err(failure), false, self.protocol));
        }
        let agent = match agent_activity::take_agent(&mut arguments) {
            Ok(agent) => agent,
            Err(failure) => return success(id, finish(Err(failure), false, self.protocol)),
        };
        let logged_arguments = Value::Object(arguments.clone());
        let (result, images) =
            if let Some(result) = project_tools::call(name, arguments.clone(), &self.project) {
                let images = matches!(
                    name,
                    project_tools::PLAY_TOOL
                        | project_tools::RENDER_TOOL
                        | project_tools::ANIMATION_STRIP_TOOL
                        | project_tools::RUN_RECIPE_TOOL
                );
                (result, images)
            } else if let Some(query) = editor_tools::parse(name, &arguments) {
                // The window refuses a query for another project than this
                // session's, in the same step that handles it.
                let session = self.project.root().ok();
                (
                    query.and_then(|query| invoke(window_project::request(session, query))),
                    editor_tools::returns_image(name),
                )
            } else {
                return error(id, -32602, format!("Unknown tool {name}"));
            };
        let result = self.log(name, &logged_arguments, agent, result);
        success(id, finish(result, images, self.protocol))
    }

    /// Record a call in the worktree's activity log for the Agents panel.
    ///
    /// A logging failure is reported beside a successful result, because the
    /// call itself happened.
    fn log(
        &self,
        name: &str,
        arguments: &Value,
        agent: Option<String>,
        result: Result<Value>,
    ) -> Result<Value> {
        // The live tools can name the window's worktree when the server has no project.
        let worktree = self.project.root().map(Path::to_owned).ok().or_else(|| {
            let value = result.as_ref().ok()?;
            Some(PathBuf::from(value["project"]["worktree"].as_str()?))
        });
        let Some(worktree) = worktree else {
            return result;
        };
        let session = agent_activity::Session {
            agent,
            ..self.activity.clone()
        };
        let entry = activity::describe(name, arguments, &result);
        let recorded = self
            .project
            .state()
            .and_then(|state| agent_activity::record(state, &worktree, &session, entry));
        let problem = match recorded {
            Ok(image_errors) if image_errors.is_empty() => return result,
            Ok(image_errors) => format!(
                "Some images were not copied into the activity log: {}",
                image_errors.join("; ")
            ),
            Err(failure) => ErrorChain(failure.as_ref()).to_string(),
        };
        match result {
            Ok(mut value) => {
                if let Some(object) = value.as_object_mut() {
                    object.insert("activity_log_error".to_owned(), json!(problem));
                }
                Ok(value)
            }
            Err(failure) => {
                steelgum_platform::log::error(format_args!(
                    "Steelgum could not log a failed {name} call: {problem}"
                ));
                Err(failure)
            }
        }
    }
}

impl Session {
    fn check_access(&self) -> Result<()> {
        let path = self
            .settings
            .as_ref()
            .map_err(|message| anyhow::anyhow!("{message}"))?;
        anyhow::ensure!(Settings::agent_access(path)?.mcp_enabled, ACCESS_OFF);
        Ok(())
    }
}

fn success(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: Value, code: i32, message: impl AsRef<str>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {"code": code, "message": message.as_ref()}
    })
}

pub(super) fn tools() -> Value {
    let mut tools = editor_tools::definitions();
    tools.extend(project_tools::definitions());
    for tool in &mut tools {
        tool["inputSchema"]["properties"][agent_activity::AGENT_ARGUMENT] =
            agent_activity::agent_schema();
    }
    Value::Array(tools)
}

#[cfg(test)]
mod tests;

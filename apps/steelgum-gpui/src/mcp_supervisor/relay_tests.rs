use std::path::PathBuf;

use anyhow::{Result, bail};
use serde_json::{Value, json};

use super::server_tool::{self, Change, Engine, Project};
use super::{Host, Relay, SERVER_TOOL};

/// Records what the relay sends, as a test double for the process host.
struct FakeHost {
    client: Vec<Value>,
    /// Messages each worker received, tagged with its generation.
    worker: Vec<(u64, Value)>,
    starts: Vec<Change>,
    current: u64,
    /// The session's project root, kept across starts as the process host does.
    project: PathBuf,
    fail_start: bool,
    access: bool,
}

impl FakeHost {
    fn new() -> Self {
        Self {
            client: Vec::new(),
            worker: Vec::new(),
            starts: Vec::new(),
            current: 0,
            project: PathBuf::from("/work/groundsector"),
            fail_start: false,
            access: true,
        }
    }

    fn take_client(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.client)
    }

    fn take_worker(&mut self) -> Vec<(u64, Value)> {
        std::mem::take(&mut self.worker)
    }
}

impl Host for FakeHost {
    fn to_client(&mut self, message: &[u8]) -> Result<()> {
        self.client.push(serde_json::from_slice(message)?);
        Ok(())
    }

    fn to_worker(&mut self, message: &[u8]) -> Result<()> {
        self.worker
            .push((self.current, serde_json::from_slice(message)?));
        Ok(())
    }

    fn start_worker(&mut self, change: Change) -> Result<u64> {
        if self.fail_start {
            bail!("no build there");
        }
        match &change.project {
            Some(Project::Folder(folder)) if !folder.starts_with("/work") => {
                bail!("{} has no steelgum.json", folder.display());
            }
            Some(Project::Folder(folder)) => self.project.clone_from(folder),
            Some(Project::Configured) => self.project = PathBuf::from("/work/groundsector"),
            None => {}
        }
        self.starts.push(change);
        self.current += 1;
        Ok(self.current)
    }

    fn check_access(&self) -> Result<()> {
        if !self.access {
            bail!("Agent access is off");
        }
        Ok(())
    }

    fn report(&self) -> Value {
        json!({"worker": {"pid": 40 + self.current}, "project": {"root": self.project}})
    }

    fn log(&mut self, _message: &str) {}
}

fn send(relay: &mut Relay, host: &mut FakeHost, message: Value) {
    relay
        .client_line(host, serde_json::to_vec(&message).unwrap())
        .unwrap();
}

fn answer(relay: &mut Relay, host: &mut FakeHost, generation: u64, message: Value) {
    relay
        .worker_line(host, generation, serde_json::to_vec(&message).unwrap())
        .unwrap();
}

fn initialize_request() -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}})
}

fn initialize_reply(id: Value, commit: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": {
        "protocolVersion": "2025-06-18",
        "capabilities": {"tools": {}},
        "serverInfo": {"name": "steelgum", "version": "0.1.1"},
        "_meta": {"steelgum/build": {"commit": commit, "live_window_protocol": 2}}
    }})
}

fn call(id: u64, name: &str, arguments: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call", "params": {"name": name, "arguments": arguments}})
}

/// A relay whose first worker (generation 1) has completed the handshake.
fn initialized() -> (Relay, FakeHost) {
    let mut relay = Relay::default();
    let mut host = FakeHost::new();
    relay.start(&mut host).unwrap();
    send(&mut relay, &mut host, initialize_request());
    answer(&mut relay, &mut host, 1, initialize_reply(json!(1), "aaa"));
    send(
        &mut relay,
        &mut host,
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
    );
    host.take_client();
    host.take_worker();
    (relay, host)
}

#[test]
fn forwards_the_handshake_and_announces_tool_list_changes() {
    let mut relay = Relay::default();
    let mut host = FakeHost::new();
    relay.start(&mut host).unwrap();
    send(&mut relay, &mut host, initialize_request());
    answer(&mut relay, &mut host, 1, initialize_reply(json!(1), "aaa"));
    let reply = &host.client[0];
    assert_eq!(
        reply["result"]["capabilities"]["tools"]["listChanged"],
        true
    );
    assert_eq!(host.worker[0].1["method"], "initialize");

    send(
        &mut relay,
        &mut host,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    answer(
        &mut relay,
        &mut host,
        1,
        json!({"jsonrpc": "2.0", "id": 2, "result": {"tools": [{"name": "steelgum_status"}]}}),
    );
    let names: Vec<_> = host.client[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["steelgum_status", SERVER_TOOL]);
}

#[test]
fn waits_for_the_request_in_flight_then_swaps_and_replays_initialize() {
    let (mut relay, mut host) = initialized();
    assert!(relay.idle());
    send(&mut relay, &mut host, call(5, "steelgum_render", json!({})));
    assert!(!relay.idle());
    relay.binary_changed(&mut host).unwrap();
    // The worker is busy, so it keeps running and later calls wait.
    assert_eq!(host.starts.len(), 1);
    send(
        &mut relay,
        &mut host,
        call(6, "steelgum_project", json!({})),
    );
    assert_eq!(host.take_worker().len(), 1);

    answer(
        &mut relay,
        &mut host,
        1,
        json!({"jsonrpc": "2.0", "id": 5, "result": {"content": []}}),
    );
    assert_eq!(host.starts, [Change::default(), Change::default()]);
    let replayed = host.take_worker();
    assert_eq!(replayed.len(), 1);
    assert_eq!(replayed[0].0, 2);
    assert_eq!(replayed[0].1["method"], "initialize");
    assert_eq!(replayed[0].1["params"]["protocolVersion"], "2025-06-18");
    let replay_id = replayed[0].1["id"].clone();
    assert_ne!(replay_id, json!(1));

    answer(&mut relay, &mut host, 2, initialize_reply(replay_id, "bbb"));
    let to_worker: Vec<_> = host.take_worker().into_iter().map(|(_, m)| m).collect();
    assert_eq!(to_worker[0]["method"], "notifications/initialized");
    assert_eq!(to_worker[1]["id"], 6);
    // The client sees the reply to its own call and the change, never the replay.
    let client = host.take_client();
    assert_eq!(client.len(), 2);
    assert_eq!(client[0]["id"], 5);
    assert_eq!(client[1]["method"], "notifications/tools/list_changed");
}

#[test]
fn fails_the_request_in_flight_when_the_worker_crashes_and_restarts_it() {
    let (mut relay, mut host) = initialized();
    send(&mut relay, &mut host, call(7, "steelgum_play", json!({})));
    assert_eq!(host.take_worker().len(), 1);
    relay.worker_exited(&mut host, 1, "signal 11").unwrap();
    let client = host.take_client();
    assert_eq!(client[0]["id"], 7);
    assert_eq!(client[0]["error"]["code"], -32603);
    let text = client[0]["error"]["message"].as_str().unwrap();
    assert!(
        text.contains("signal 11") && text.contains("restarted"),
        "{text}"
    );
    assert_eq!(host.starts.len(), 2);
    let replay_id = host.take_worker()[0].1["id"].clone();
    answer(&mut relay, &mut host, 2, initialize_reply(replay_id, "aaa"));
    assert_eq!(
        host.take_client()[0]["method"],
        "notifications/tools/list_changed"
    );
}

#[test]
fn does_not_restart_a_worker_that_never_answered() {
    let mut relay = Relay::default();
    let mut host = FakeHost::new();
    relay.start(&mut host).unwrap();
    send(&mut relay, &mut host, initialize_request());
    relay.worker_exited(&mut host, 1, "exit status: 2").unwrap();
    assert_eq!(host.starts.len(), 1);
    assert_eq!(host.take_client()[0]["error"]["code"], -32603);

    send(
        &mut relay,
        &mut host,
        json!({"jsonrpc": "2.0", "id": 2, "method": "ping"}),
    );
    let refused = host.take_client();
    let text = refused[0]["error"]["message"].as_str().unwrap();
    assert!(text.contains("not running"), "{text}");

    // A rebuild starts a fresh worker.
    relay.binary_changed(&mut host).unwrap();
    assert_eq!(host.starts.len(), 2);
}

#[test]
fn answers_a_server_call_after_earlier_replies() {
    let (mut relay, mut host) = initialized();
    send(&mut relay, &mut host, call(3, "steelgum_scene", json!({})));
    send(
        &mut relay,
        &mut host,
        call(4, SERVER_TOOL, json!({"agent": "gs-1a/check"})),
    );
    assert!(host.client.is_empty());
    answer(
        &mut relay,
        &mut host,
        1,
        json!({"jsonrpc": "2.0", "id": 3, "result": {"content": []}}),
    );
    let client = host.take_client();
    assert_eq!(client[0]["id"], 3);
    assert_eq!(client[1]["id"], 4);
    let report = &client[1]["result"]["structuredContent"];
    assert_eq!(report["worker"]["commit"], "aaa");
    assert_eq!(report["worker"]["pid"], 41);
    assert_eq!(report["mcp_protocol"], "2025-06-18");
    // Only the scene call reached the worker.
    assert_eq!(host.take_worker().len(), 1);
}

#[test]
fn switches_to_another_engine_worktree_then_announces_the_change() {
    let (mut relay, mut host) = initialized();
    send(
        &mut relay,
        &mut host,
        call(
            8,
            SERVER_TOOL,
            json!({"engine_worktree": "/work/steelgum-materials"}),
        ),
    );
    assert_eq!(
        host.starts[1].engine,
        Some(Engine::Worktree(PathBuf::from("/work/steelgum-materials")))
    );
    let replay_id = host.take_worker()[0].1["id"].clone();
    assert!(host.client.is_empty());
    answer(&mut relay, &mut host, 2, initialize_reply(replay_id, "ccc"));
    let client = host.take_client();
    assert_eq!(client[0]["id"], 8);
    assert_eq!(
        client[0]["result"]["structuredContent"]["worker"]["commit"],
        "ccc"
    );
    assert_eq!(client[1]["method"], "notifications/tools/list_changed");

    send(
        &mut relay,
        &mut host,
        call(9, SERVER_TOOL, json!({"engine_worktree": null})),
    );
    assert_eq!(host.starts[2].engine, Some(Engine::Own));
}

#[test]
fn keeps_the_running_worker_when_a_switch_cannot_start() {
    let (mut relay, mut host) = initialized();
    host.fail_start = true;
    send(
        &mut relay,
        &mut host,
        call(8, SERVER_TOOL, json!({"engine_worktree": "/missing"})),
    );
    let client = host.take_client();
    assert_eq!(client[0]["result"]["isError"], true);
    let text = client[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("no build there"), "{text}");
    send(
        &mut relay,
        &mut host,
        call(9, "steelgum_project", json!({})),
    );
    assert_eq!(
        host.take_worker()[0],
        (1, call(9, "steelgum_project", json!({})))
    );
}

#[test]
fn rejects_bad_server_arguments_and_respects_agent_access() {
    let (mut relay, mut host) = initialized();
    for arguments in [
        json!({"engine_worktree": "relative/path"}),
        json!({"worktree": "/game"}),
    ] {
        send(&mut relay, &mut host, call(1, SERVER_TOOL, arguments));
        assert_eq!(host.take_client()[0]["result"]["isError"], true);
    }
    host.access = false;
    send(&mut relay, &mut host, call(2, SERVER_TOOL, json!({})));
    assert_eq!(host.take_client()[0]["result"]["isError"], true);
    assert_eq!(host.starts.len(), 1);
}

#[test]
fn ignores_output_from_a_replaced_worker() {
    let (mut relay, mut host) = initialized();
    relay.binary_changed(&mut host).unwrap();
    answer(
        &mut relay,
        &mut host,
        1,
        json!({"jsonrpc": "2.0", "method": "notifications/message"}),
    );
    relay.worker_exited(&mut host, 1, "exit status: 0").unwrap();
    assert!(host.client.is_empty());
    assert_eq!(host.starts.len(), 2);
}

#[test]
fn rejects_an_invalid_agent_on_a_server_call() {
    let (mut relay, mut host) = initialized();
    send(
        &mut relay,
        &mut host,
        call(5, SERVER_TOOL, json!({"agent": 3})),
    );
    let reply = host.take_client();
    assert_eq!(reply[0]["result"]["isError"], true);
    assert_eq!(
        server_tool::definition()["inputSchema"]["properties"]["agent"]["type"],
        "string"
    );
}

#[test]
fn switches_the_project_and_reports_the_old_and_new_roots() {
    let (mut relay, mut host) = initialized();
    send(
        &mut relay,
        &mut host,
        call(
            10,
            SERVER_TOOL,
            json!({"project": "/work/groundsector-props"}),
        ),
    );
    assert_eq!(
        host.starts[1],
        Change {
            engine: None,
            project: Some(Project::Folder(PathBuf::from("/work/groundsector-props"))),
        }
    );
    let replay_id = host.take_worker()[0].1["id"].clone();
    answer(&mut relay, &mut host, 2, initialize_reply(replay_id, "aaa"));
    let client = host.take_client();
    let report = &client[0]["result"]["structuredContent"];
    assert_eq!(report["project"]["root"], "/work/groundsector-props");
    assert_eq!(report["previous_project"]["root"], "/work/groundsector");
    assert_eq!(client[1]["method"], "notifications/tools/list_changed");

    // A crash restart keeps the session's choices: it asks for no change.
    send(
        &mut relay,
        &mut host,
        call(11, "steelgum_validate", json!({})),
    );
    relay.worker_exited(&mut host, 2, "signal 9").unwrap();
    assert_eq!(host.starts[2], Change::default());
    send(&mut relay, &mut host, call(12, SERVER_TOOL, json!({})));
    let replay_id = host
        .take_worker()
        .into_iter()
        .find(|(_, message)| message["method"] == "initialize")
        .unwrap()
        .1["id"]
        .clone();
    answer(&mut relay, &mut host, 3, initialize_reply(replay_id, "aaa"));
    let report = host
        .take_client()
        .into_iter()
        .find(|message| message["id"] == 12)
        .unwrap();
    let report = &report["result"]["structuredContent"];
    assert_eq!(report["project"]["root"], "/work/groundsector-props");
    assert!(report.get("previous_project").is_none());
}

#[test]
fn refuses_a_folder_that_is_not_a_project_and_keeps_the_worker() {
    let (mut relay, mut host) = initialized();
    send(
        &mut relay,
        &mut host,
        call(10, SERVER_TOOL, json!({"project": "/tmp/empty"})),
    );
    let client = host.take_client();
    assert_eq!(client[0]["result"]["isError"], true);
    let text = client[0]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("/tmp/empty has no steelgum.json"), "{text}");
    assert_eq!(host.starts.len(), 1);
    send(
        &mut relay,
        &mut host,
        call(11, "steelgum_validate", json!({})),
    );
    assert_eq!(host.take_worker()[0].0, 1);
}

#[test]
fn waits_for_the_busy_worker_before_switching_the_project() {
    let (mut relay, mut host) = initialized();
    send(
        &mut relay,
        &mut host,
        call(3, "steelgum_run_recipe", json!({})),
    );
    send(
        &mut relay,
        &mut host,
        call(
            4,
            SERVER_TOOL,
            json!({"project": "/work/groundsector-props"}),
        ),
    );
    assert_eq!(host.starts.len(), 1, "the recipe run is still in flight");
    answer(
        &mut relay,
        &mut host,
        1,
        json!({"jsonrpc": "2.0", "id": 3, "result": {"content": []}}),
    );
    assert_eq!(host.starts.len(), 2);
}

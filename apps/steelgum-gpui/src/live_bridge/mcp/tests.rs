//! The MCP worker's protocol handling, routing, access check and activity log.

use super::*;
use crate::live_bridge::activity::{CAPTURE_TOOL, OBJECTS_TOOL, STATUS_TOOL};
use crate::live_bridge::{Query, Revision};

/// A session whose settings file turns agent access on or off.
fn session(folder: &Path, enabled: bool) -> Session {
    let settings = folder.join("settings.json");
    std::fs::write(
        &settings,
        json!({"agents": {"mcp_enabled": enabled}}).to_string(),
    )
    .unwrap();
    Session {
        protocol: None,
        project: ProjectContext::new(Some(folder.to_owned())),
        settings: Ok(settings),
        activity: activity::server_session(),
    }
}

#[test]
fn initializes_and_routes_calls_without_replying_to_notifications() {
    let input = b"
{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}
{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}
{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}
{\"jsonrpc\":\"2.0\",\"id\":\"capture\",\"method\":\"tools/call\",\"params\":{\"name\":\"steelgum_capture\",\"arguments\":{\"object_id\":\"crate\",\"revision\":\"before\"}}}
";
    let mut output = Vec::new();
    let folder = tempfile::tempdir().unwrap();
    serve(
        input.strip_prefix(b"\n").unwrap(),
        &mut output,
        |request: Request| {
            assert!(
                matches!(request.query, Query::Capture { object_id: Some(ref id), revision: Some(Revision::Before) } if id == "crate")
            );
            // This session has no project, so it expects none.
            assert_eq!(request.expected_project, None);
            Ok(json!({"revision": "before"}))
        },
        session(folder.path(), true),
    )
    .unwrap();
    let replies: Vec<Value> = output
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
        .collect();
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    let names: Vec<_> = replies[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            STATUS_TOOL,
            OBJECTS_TOOL,
            CAPTURE_TOOL,
            editor_tools::LIST_COMMANDS_TOOL,
            editor_tools::RUN_COMMAND_TOOL,
            project_tools::PROJECT_TOOL,
            project_tools::SCENE_TOOL,
            project_tools::VALIDATE_TOOL,
            project_tools::EDIT_TOOL,
            project_tools::FLAGS_TOOL,
            project_tools::RUN_PLAYTEST_TOOL,
            project_tools::PLAY_TOOL,
            project_tools::RENDER_TOOL,
            project_tools::INSPECT_ASSET_TOOL,
            project_tools::IMPORT_ASSET_TOOL,
            project_tools::LIST_CAPABILITIES_TOOL,
            project_tools::REBUILD_SKELETON_TOOL,
            project_tools::ANIMATION_STRIP_TOOL,
            project_tools::RUN_RECIPE_TOOL,
            project_tools::RESOLVE_FLAG_TOOL,
            "steelgum_materials",
            "steelgum_edit_material",
            "steelgum_assign_material",
            "steelgum_verify_game",
            "steelgum_find_references",
            "steelgum_rename_id",
            "steelgum_upgrade_project",
            "steelgum_adopt_assets",
            super::super::authoring_tools::EDIT_SCENE_TOOL,
            super::super::authoring_tools::DOCUMENTS_TOOL,
            super::super::authoring_tools::EDIT_DOCUMENT_TOOL,
        ]
    );
    assert_eq!(replies[2]["id"], "capture");
    assert_eq!(
        replies[2]["result"]["structuredContent"]["revision"],
        "before"
    );
}

#[test]
fn distinguishes_tool_errors_from_protocol_errors() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = session(folder.path(), true);
    session.protocol = Some(LATEST_PROTOCOL);
    let mut invoke = |_| -> Result<Value> { anyhow::bail!("Open Steelgum before querying it") };
    let status = session
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name": STATUS_TOOL}}),
            &mut invoke,
        )
        .unwrap();
    assert_eq!(status["result"]["isError"], true);
    let unknown = session
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"unknown"}}),
            &mut invoke,
        )
        .unwrap();
    assert_eq!(unknown["error"]["code"], -32602);
    let project = session
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name": project_tools::PROJECT_TOOL}}),
            &mut invoke,
        )
        .unwrap();
    assert_eq!(project["result"]["isError"], true);
}

#[test]
fn routes_list_commands_and_window_captures_to_the_window() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = session(folder.path(), true);
    session.protocol = Some(LATEST_PROTOCOL);
    let mut queries = Vec::new();
    let mut invoke = |request: Request| -> Result<Value> {
        let reply = match &request.query {
            Query::RunCommand { id, .. } => json!({"command": id}),
            _ => json!({"ok": true}),
        };
        queries.push(request.query);
        Ok(reply)
    };
    let mut call = |name: &str, arguments: Value| {
        session
            .handle(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name": name, "arguments": arguments}}),
                &mut invoke,
            )
            .unwrap()
    };
    let ran = call(
        editor_tools::RUN_COMMAND_TOOL,
        json!({"id": "object.select", "arguments": {"object_id": "crate"}}),
    );
    assert_eq!(
        ran["result"]["structuredContent"]["command"],
        "object.select"
    );
    call(editor_tools::LIST_COMMANDS_TOOL, json!({}));
    call(CAPTURE_TOOL, json!({"target": "window"}));
    call(CAPTURE_TOOL, json!({"target": "properties"}));
    call(CAPTURE_TOOL, json!({"target": "viewport"}));
    for (arguments, issue) in [
        (json!({"target": "sidebar"}), "Unknown capture target"),
        (
            json!({"target": "window", "object_id": "crate"}),
            "viewport target only",
        ),
    ] {
        let refused = call(CAPTURE_TOOL, arguments);
        assert_eq!(refused["result"]["isError"], true);
        let text = refused["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(issue), "{text}");
    }
    let missing = call(editor_tools::RUN_COMMAND_TOOL, json!({}));
    assert_eq!(missing["result"]["isError"], true);
    assert!(matches!(
        &queries[..],
        [
            Query::RunCommand { id, arguments },
            Query::ListCommands,
            Query::CaptureWindow { panel: None },
            Query::CaptureWindow { panel: Some(crate::live_bridge::EditorPanel::Properties) },
            Query::Capture { object_id: None, revision: None },
        ] if id == "object.select" && arguments["object_id"] == "crate"
    ));
}

/// A client that still shows only object_id and revision kept an old tool list.
#[test]
fn tools_list_offers_capture_targets() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = session(folder.path(), true);
    session.protocol = Some(LATEST_PROTOCOL);
    let mut invoke = |_| -> Result<Value> { panic!("tools/list must not reach the editor") };
    let listed = session
        .handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
            &mut invoke,
        )
        .unwrap();
    let capture = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == CAPTURE_TOOL)
        .unwrap();
    let properties = &capture["inputSchema"]["properties"];
    assert!(properties["object_id"].is_object() && properties["revision"].is_object());
    let targets = properties["target"]["enum"].as_array().unwrap();
    for target in ["viewport", "window", "properties"] {
        assert!(targets.contains(&json!(target)), "{target}: {targets:?}");
    }
}

#[test]
fn refuses_every_tool_while_agent_access_is_off() {
    let folder = tempfile::tempdir().unwrap();
    let mut session = session(folder.path(), false);
    session.protocol = Some(LATEST_PROTOCOL);
    let mut invoke = |_| -> Result<Value> { panic!("a refused call must not reach the editor") };
    for name in [STATUS_TOOL, project_tools::PROJECT_TOOL] {
        let reply = session
            .handle(
                json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name": name}}),
                &mut invoke,
            )
            .unwrap();
        assert_eq!(reply["result"]["isError"], true);
        assert_eq!(reply["result"]["content"][0]["text"], ACCESS_OFF);
    }
}

#[test]
fn logs_calls_with_the_client_and_agent_label() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path().join("game");
    std::fs::create_dir_all(root.join("scenes"))?;
    std::fs::write(
        root.join("steelgum.json"),
        r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null}"#,
    )?;
    std::fs::write(
        root.join("scenes/room.json"),
        steelgum::scene_fixture::upgrade(
            r#"{"version":1,"objects":[{"id":"crate","center":[0,0.5,0],"size":[1,1,1],"color":[1,2,3],"solid":true}]}"#,
            "scenes/room.json",
        ),
    )?;
    let root = root.canonicalize()?;
    let state = folder.path().join("state");
    let mut session = session(folder.path(), true);
    session.project = ProjectContext::at(&root, &state);
    let mut invoke = |_| -> Result<Value> { panic!("no live tool is called") };
    let mut call = |message: Value| session.handle(message, &mut invoke).unwrap();
    call(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion": LATEST_PROTOCOL,
            "clientInfo": {"name": "claude-code", "version": "2.1.0"}
        }}),
    );
    let tools = call(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    for tool in tools["result"]["tools"].as_array().unwrap() {
        assert_eq!(
            tool["inputSchema"]["properties"]["agent"]["type"], "string",
            "{}",
            tool["name"]
        );
    }
    let scene = call(
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
            "name": project_tools::SCENE_TOOL,
            "arguments": {"id_prefix": "cr", "agent": "gs-1a/roof-check"}
        }}),
    );
    assert_eq!(scene["result"]["structuredContent"]["object_count"], 1);
    let wrong = call(
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name": project_tools::SCENE_TOOL, "arguments": {"agent": 3}
        }}),
    );
    assert_eq!(wrong["result"]["isError"], true);
    let missing = call(
        json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{
            "name": project_tools::SCENE_TOOL, "arguments": {"scene": "scenes/none.json"}
        }}),
    );
    assert_eq!(missing["result"]["isError"], true);

    let log = agent_activity::read_log(&state, &root)?;
    assert_eq!(
        log.entries.len(),
        2,
        "a rejected agent argument is not a call"
    );
    let first = &log.entries[0];
    assert_eq!(
        first.summary,
        "Read 1 object(s) matching \"cr\" in scenes/room.json"
    );
    assert_eq!(first.objects, ["crate"]);
    assert_eq!(first.session.agent.as_deref(), Some("gs-1a/roof-check"));
    assert_eq!(first.session.server_pid, std::process::id());
    let client = first.session.client.as_ref().unwrap();
    assert_eq!(
        (client.name.as_str(), client.version.as_deref()),
        ("claude-code", Some("2.1.0"))
    );
    let second = &log.entries[1];
    assert_eq!(second.session.agent, None);
    assert!(second.error.is_some() && second.summary.starts_with("Failed: "));
    Ok(())
}

#[test]
fn attaches_the_session_project_to_every_window_query() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path().canonicalize()?;
    let mut session = session(folder.path(), true);
    session.project = ProjectContext::at(&root, &folder.path().join("state"));
    session.protocol = Some(LATEST_PROTOCOL);
    let mut expected = Vec::new();
    let mut invoke = |request: Request| -> Result<Value> {
        expected.push(request.expected_project);
        Ok(json!({"ok": true}))
    };
    for (name, arguments) in [
        (STATUS_TOOL, json!({})),
        (OBJECTS_TOOL, json!({})),
        (CAPTURE_TOOL, json!({"target": "window"})),
        (editor_tools::LIST_COMMANDS_TOOL, json!({})),
        (
            editor_tools::RUN_COMMAND_TOOL,
            json!({"id": "panel.objects"}),
        ),
    ] {
        session.handle(
            json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name": name, "arguments": arguments}}),
            &mut invoke,
        );
    }
    assert_eq!(expected, vec![Some(root); 5]);
    Ok(())
}

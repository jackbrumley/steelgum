use std::fs::File;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::editor_tools;
use super::project_tools::{self, ProjectContext};
use super::{MAX_REQUEST_BYTES, Query, Revision, query_live};
use crate::settings::Settings;

const LATEST_PROTOCOL: &str = "2025-11-25";
const STRUCTURED_PROTOCOL: &str = "2025-06-18";
const LEGACY_PROTOCOL: &str = "2025-03-26";
const MAX_IMAGE_BYTES: usize = 1024 * 1024;

const STATUS_TOOL: &str = "steelgum_status";
const OBJECTS_TOOL: &str = "steelgum_list_objects";
const CAPTURE_TOOL: &str = "steelgum_capture";
pub(crate) const ACCESS_OFF: &str = "Agent access is off. Turn on MCP tools in Steelgum under Settings → Agent Access, then call the tool again.";

pub(super) fn run(project: Option<PathBuf>) -> Result<()> {
    serve(
        io::stdin().lock(),
        io::stdout().lock(),
        query_live,
        Session {
            protocol: None,
            project: ProjectContext::new(project),
            settings: Settings::path().map_err(|error| format!("{error:#}")),
        },
    )
}

fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    mut invoke: impl FnMut(Query) -> Result<Value>,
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
}

impl Session {
    fn handle(
        &mut self,
        message: Value,
        invoke: &mut impl FnMut(Query) -> Result<Value>,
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
        let protocol = match requested {
            LEGACY_PROTOCOL => LEGACY_PROTOCOL,
            STRUCTURED_PROTOCOL => STRUCTURED_PROTOCOL,
            _ => LATEST_PROTOCOL,
        };
        self.protocol = Some(protocol);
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
        invoke: &mut impl FnMut(Query) -> Result<Value>,
    ) -> Value {
        let Some(name) = params["name"].as_str() else {
            return error(id, -32602, "tools/call requires a tool name");
        };
        let arguments = match params.get("arguments") {
            Some(Value::Object(arguments)) => arguments.clone(),
            None => Map::new(),
            Some(_) => return error(id, -32602, "Tool arguments must be an object"),
        };
        if let Err(failure) = self.check_access() {
            return success(id, finish(Err(failure), false, self.protocol));
        }
        if let Some(result) = project_tools::call(name, arguments.clone(), &self.project) {
            let images = matches!(name, project_tools::PLAY_TOOL | project_tools::RENDER_TOOL);
            return success(id, finish(result, images, self.protocol));
        }
        if let Some(query) = editor_tools::parse(name, &arguments) {
            return success(id, finish(query.and_then(invoke), false, self.protocol));
        }
        let query = match name {
            STATUS_TOOL | OBJECTS_TOOL if !arguments.is_empty() => {
                Err(anyhow::anyhow!("This tool takes no arguments"))
            }
            STATUS_TOOL => Ok(Query::Status),
            OBJECTS_TOOL => Ok(Query::ListObjects),
            CAPTURE_TOOL => parse_capture(arguments),
            _ => return error(id, -32602, format!("Unknown tool {name}")),
        };
        let result = query.and_then(invoke);
        success(id, finish(result, name == CAPTURE_TOOL, self.protocol))
    }
}

impl Session {
    fn check_access(&self) -> Result<()> {
        let path = self
            .settings
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        anyhow::ensure!(Settings::agent_access(path)?.mcp_enabled, ACCESS_OFF);
        Ok(())
    }
}

fn finish(result: Result<Value>, include_image: bool, protocol: Option<&str>) -> Value {
    match result {
        Ok(data) => tool_result(data, include_image, protocol),
        Err(failure) => json!({
            "content": [{"type": "text", "text": format!("{failure:#}")}],
            "isError": true
        }),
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

fn tools() -> Value {
    let no_arguments = json!({"type": "object", "additionalProperties": false});
    let mut tools = json!([
        {
            "name": STATUS_TOOL,
            "description": "Read the open Steelgum window's project, runner, selection, and errors. Needs a running Steelgum window.",
            "inputSchema": no_arguments,
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": OBJECTS_TOOL,
            "description": "List objects and unsaved-versus-Git changes from the open Steelgum window. Needs a running Steelgum window.",
            "inputSchema": no_arguments,
            "annotations": {"readOnlyHint": true}
        },
        {
            "name": CAPTURE_TOOL,
            "description": "Capture a PNG of the visible viewport, or frame an object by its stable ID. A target of window, or of a panel, captures the editor window as drawn instead. Needs a running Steelgum window.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "object_id": {"type": "string", "minLength": 1},
                    "revision": {"type": "string", "enum": ["before", "after"]},
                    "target": {"type": "string", "enum": editor_tools::capture_targets()}
                },
                "dependentRequired": {"revision": ["object_id"]}
            }
        }
    ]);
    let list = tools
        .as_array_mut()
        .expect("tool definitions form an array");
    list.extend(project_tools::definitions());
    list.extend(editor_tools::definitions());
    tools
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CaptureArgs {
    object_id: Option<String>,
    revision: Option<Revision>,
    target: Option<String>,
}

fn parse_capture(arguments: Map<String, Value>) -> Result<Query> {
    let CaptureArgs {
        object_id,
        revision,
        target,
    } = serde_json::from_value(Value::Object(arguments))?;
    if let Some(target) = target.filter(|target| target != "viewport") {
        anyhow::ensure!(
            object_id.is_none() && revision.is_none(),
            "object_id and revision apply to the viewport target only"
        );
        return editor_tools::capture_target(&target);
    }
    if object_id.as_ref().is_some_and(String::is_empty) {
        anyhow::bail!("object_id must contain a stable object ID");
    }
    if revision.is_some() && object_id.is_none() {
        anyhow::bail!("A capture revision requires an object ID");
    }
    Ok(Query::Capture {
        object_id,
        revision,
    })
}

fn tool_result(data: Value, include_image: bool, protocol: Option<&str>) -> Value {
    let mut content = vec![json!({"type": "text", "text": data.to_string()})];
    if include_image {
        // A viewport capture has one `png_path`; game captures and renders list several.
        let paths = std::iter::once(&data["png_path"]).chain(
            data["captures"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| &c["png_path"]),
        );
        content.extend(paths.filter_map(|path| screenshot_content(path.as_str()?)));
    }
    let mut result = json!({"content": content});
    if protocol != Some(LEGACY_PROTOCOL) && data.is_object() {
        result["structuredContent"] = data;
    }
    result
}

fn screenshot_content(path: &str) -> Option<Value> {
    // Only a successful response from the local bridge or a game capture supplies the path.
    let path = Path::new(path);
    if !path.is_absolute()
        || path.extension()? != "png"
        || !std::fs::symlink_metadata(path).ok()?.is_file()
    {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take((MAX_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > MAX_IMAGE_BYTES || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    Some(json!({
        "type": "image",
        "mimeType": "image/png",
        "data": STANDARD.encode(bytes)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            |query| {
                assert!(
                    matches!(query, Query::Capture { object_id: Some(ref id), revision: Some(Revision::Before) } if id == "crate")
                );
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
        assert_eq!(replies[0]["result"]["protocolVersion"], STRUCTURED_PROTOCOL);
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
                project_tools::PROJECT_TOOL,
                project_tools::SCENE_TOOL,
                project_tools::VALIDATE_TOOL,
                project_tools::EDIT_TOOL,
                project_tools::FLAGS_TOOL,
                project_tools::RUN_PLAYTEST_TOOL,
                project_tools::PLAY_TOOL,
                project_tools::RENDER_TOOL,
                project_tools::INSPECT_ASSET_TOOL,
                project_tools::RESOLVE_FLAG_TOOL,
                "steelgum_materials",
                "steelgum_edit_material",
                "steelgum_assign_material",
                "steelgum_verify_game",
                "steelgum_find_references",
                "steelgum_rename_id",
                super::super::authoring_tools::EDIT_SCENE_TOOL,
                super::super::authoring_tools::DOCUMENTS_TOOL,
                super::super::authoring_tools::EDIT_DOCUMENT_TOOL,
                editor_tools::COMMANDS_TOOL,
                editor_tools::RUN_COMMAND_TOOL,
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
    fn routes_editor_commands_and_window_captures_to_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let mut session = session(folder.path(), true);
        session.protocol = Some(LATEST_PROTOCOL);
        let mut queries = Vec::new();
        let mut invoke = |query: Query| -> Result<Value> {
            let reply = match &query {
                Query::RunCommand { id, .. } => json!({"command": id}),
                _ => json!({"ok": true}),
            };
            queries.push(query);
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
        call(editor_tools::COMMANDS_TOOL, json!({}));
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
                Query::EditorCommands,
                Query::CaptureWindow { panel: None },
                Query::CaptureWindow { panel: Some(crate::live_bridge::EditorPanel::Properties) },
                Query::Capture { object_id: None, revision: None },
            ] if id == "object.select" && arguments["object_id"] == "crate"
        ));
    }

    #[test]
    fn refuses_every_tool_while_agent_access_is_off() {
        let folder = tempfile::tempdir().unwrap();
        let mut session = session(folder.path(), false);
        session.protocol = Some(LATEST_PROTOCOL);
        let mut invoke =
            |_| -> Result<Value> { panic!("a refused call must not reach the editor") };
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
}

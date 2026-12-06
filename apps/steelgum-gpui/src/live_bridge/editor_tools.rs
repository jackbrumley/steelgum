//! The live MCP tools that need the open editor window: its status, its
//! objects, viewport and window captures, and its command registry. Each
//! tool becomes one [`Query`] for the window.

use anyhow::{Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::activity::{CAPTURE_TOOL, OBJECTS_TOOL, STATUS_TOOL};
use super::{EditorPanel, Query, Revision};

pub(super) const LIST_COMMANDS_TOOL: &str = "steelgum_list_commands";
pub(super) const RUN_COMMAND_TOOL: &str = "steelgum_run_command";

pub(super) fn definitions() -> Vec<Value> {
    let no_arguments = json!({"type": "object", "additionalProperties": false});
    vec![
        json!({
            "name": STATUS_TOOL,
            "description": "Read the open Steelgum window's project, runner, selection and errors, and the setup check of the external tools this computer needs, with install steps for any problem. Needs a running Steelgum window.",
            "inputSchema": no_arguments,
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": OBJECTS_TOOL,
            "description": "List objects and unsaved-versus-Git changes from the open Steelgum window. Needs a running Steelgum window.",
            "inputSchema": no_arguments,
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": CAPTURE_TOOL,
            "description": "Capture a PNG of the visible viewport, or frame an object by its stable ID. A target of window, or of a panel, captures the editor window as drawn instead. Needs a running Steelgum window.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "properties": {
                    "object_id": {"type": "string", "minLength": 1},
                    "revision": {"type": "string", "enum": ["before", "after"]},
                    "target": {"type": "string", "enum": capture_targets()}
                },
                "dependentRequired": {"revision": ["object_id"]}
            }
        }),
        json!({
            "name": LIST_COMMANDS_TOOL,
            "description": "List the open Steelgum window's editor commands: stable IDs, titles, shortcuts, arguments, whether each is enabled now and its disabled_reason, plus the window state with recent_projects and last_project_error. Needs a running Steelgum window.",
            "inputSchema": {"type": "object", "additionalProperties": false},
            "annotations": {"readOnlyHint": true}
        }),
        json!({
            "name": RUN_COMMAND_TOOL,
            "description": "Run one editor command by ID, as a person pressing its button or shortcut would, and return the window state afterwards: open panels, selection, view, unsaved draft, job and any notice or error shown. Needs a running Steelgum window.",
            "inputSchema": {
                "type": "object",
                "additionalProperties": false,
                "required": ["id"],
                "properties": {
                    "id": {"type": "string", "minLength": 1, "description": "A command ID from steelgum_list_commands, such as panel.objects."},
                    "arguments": {"type": "object", "description": "The command's arguments, such as {\"object_id\": \"crate\"}."}
                }
            }
        }),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunArgs {
    id: String,
    #[serde(default)]
    arguments: Map<String, Value>,
}

/// The query for one of these tools, or `None` when `name` is another tool.
pub(super) fn parse(name: &str, arguments: &Map<String, Value>) -> Option<Result<Query>> {
    Some(match name {
        STATUS_TOOL | OBJECTS_TOOL | LIST_COMMANDS_TOOL if !arguments.is_empty() => {
            Err(anyhow::anyhow!("This tool takes no arguments"))
        }
        STATUS_TOOL => Ok(Query::Status),
        OBJECTS_TOOL => Ok(Query::ListObjects),
        CAPTURE_TOOL => parse_capture(arguments.clone()),
        LIST_COMMANDS_TOOL => Ok(Query::ListCommands),
        RUN_COMMAND_TOOL => serde_json::from_value::<RunArgs>(Value::Object(arguments.clone()))
            .map_err(anyhow::Error::from)
            .and_then(|RunArgs { id, arguments }| {
                if id.is_empty() {
                    bail!("id must name an editor command");
                }
                Ok(Query::RunCommand { id, arguments })
            }),
        _ => return None,
    })
}

/// Whether a tool's result carries a screenshot to return inline.
pub(super) fn returns_image(name: &str) -> bool {
    name == CAPTURE_TOOL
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
        ensure!(
            object_id.is_none() && revision.is_none(),
            "object_id and revision apply to the viewport target only"
        );
        return capture_target(&target);
    }
    if object_id.as_ref().is_some_and(String::is_empty) {
        bail!("object_id must contain a stable object ID");
    }
    if revision.is_some() && object_id.is_none() {
        bail!("A capture revision requires an object ID");
    }
    Ok(Query::Capture {
        object_id,
        revision,
    })
}

/// `steelgum_capture` targets beside the default viewport.
fn capture_target(target: &str) -> Result<Query> {
    match target {
        "window" => Ok(Query::CaptureWindow { panel: None }),
        name => match EditorPanel::parse(name) {
            Some(panel) => Ok(Query::CaptureWindow { panel: Some(panel) }),
            None => bail!(
                "Unknown capture target {name}. Use viewport, window, {}.",
                EditorPanel::ALL.map(EditorPanel::name).join(", ")
            ),
        },
    }
}

/// The capture target values for the tool schema, viewport first.
fn capture_targets() -> Vec<&'static str> {
    ["viewport", "window"]
        .into_iter()
        .chain(EditorPanel::ALL.map(EditorPanel::name))
        .collect()
}

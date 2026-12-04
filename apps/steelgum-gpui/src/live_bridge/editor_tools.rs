//! Live MCP tools that drive the open editor through its command registry
//! and capture the whole window or one of its panels.

use anyhow::{Result, bail};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{EditorPanel, Query};

pub(super) const LIST_COMMANDS_TOOL: &str = "steelgum_list_commands";
pub(super) const RUN_COMMAND_TOOL: &str = "steelgum_run_command";

pub(super) fn definitions() -> Vec<Value> {
    vec![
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
        LIST_COMMANDS_TOOL if !arguments.is_empty() => {
            Err(anyhow::anyhow!("This tool takes no arguments"))
        }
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

/// `steelgum_capture` targets beside the default viewport.
pub(super) fn capture_target(target: &str) -> Result<Query> {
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
pub(super) fn capture_targets() -> Vec<&'static str> {
    ["viewport", "window"]
        .into_iter()
        .chain(EditorPanel::ALL.map(EditorPanel::name))
        .collect()
}

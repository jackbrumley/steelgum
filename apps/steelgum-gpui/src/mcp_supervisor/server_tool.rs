//! The `steelgum_server` tool the supervisor answers itself: its definition
//! and its arguments, which choose the worker's build and project folder.

use std::path::PathBuf;

use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub(super) const SERVER_TOOL: &str = "steelgum_server";

/// The Steelgum build a worker runs.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Engine {
    /// The supervisor's own executable file, which a rebuild replaces.
    Own,
    /// The debug build of another Steelgum worktree.
    Worktree(PathBuf),
}

/// The project folder a worker's project tools act on.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Project {
    /// The supervisor's `--project` folder, or the folder it started in.
    Configured,
    /// A folder chosen with `steelgum_server`'s `project` argument, such as
    /// a game worktree on a branch. It lasts for the session.
    Folder(PathBuf),
}

/// What a new worker changes. `None` keeps the session's current choice, so
/// a restart after a rebuild or a crash keeps a switched project.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Change {
    pub(super) engine: Option<Engine>,
    pub(super) project: Option<Project>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ServerArgs {
    #[serde(default, deserialize_with = "present")]
    engine_worktree: Option<Option<PathBuf>>,
    #[serde(default, deserialize_with = "present")]
    project: Option<Option<PathBuf>>,
}

/// Distinguishes an explicit `null` from a missing field.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<PathBuf>>, D::Error> {
    Option::<PathBuf>::deserialize(deserializer).map(Some)
}

/// `None` reports; `Some` switches the worker's build, project folder or both.
pub(super) fn parse_arguments(arguments: Map<String, Value>) -> Result<Option<Change>> {
    let ServerArgs {
        engine_worktree,
        project,
    } = serde_json::from_value(Value::Object(arguments))?;
    let engine = match engine_worktree {
        None => None,
        Some(None) => Some(Engine::Own),
        Some(Some(path)) => {
            ensure!(
                path.is_absolute(),
                "engine_worktree must be an absolute path"
            );
            Some(Engine::Worktree(path))
        }
    };
    let project = match project {
        None => None,
        Some(None) => Some(Project::Configured),
        Some(Some(path)) => {
            ensure!(path.is_absolute(), "project must be an absolute path");
            Some(Project::Folder(path))
        }
    };
    Ok((engine.is_some() || project.is_some()).then_some(Change { engine, project }))
}

pub(super) fn definition() -> Value {
    json!({
        "name": SERVER_TOOL,
        "description": "Report the Steelgum build that serves these tools and the project folder they act on: its binary, build time, Git commit, protocol versions, engine worktree and project root. The server restarts its worker after a rebuild and announces the new tool list. Pass engine_worktree to serve the tools from another Steelgum worktree's debug build, or null to return to the configured binary. Pass project to point every project tool at another project folder, such as a game worktree on a branch, or null to return to the configured project. A switch waits until the worker is idle and lasts for the session.",
        "inputSchema": {
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "engine_worktree": {
                    "type": ["string", "null"],
                    "minLength": 1,
                    "description": "Absolute path of a Steelgum engine worktree whose apps/steelgum-gpui/target/debug build should serve the tools. It is not built: run `cargo dev --build-only` there first. Not the game checkout that steelgum_play's `worktree` chooses."
                },
                "project": {
                    "type": ["string", "null"],
                    "minLength": 1,
                    "description": "Absolute path of a Steelgum project folder with a valid steelgum.json, such as a game worktree. Project tools (steelgum_run_recipe, steelgum_edit_document, steelgum_validate and the rest) then read and write it. Live window tools refuse while the open window shows another project."
                },
                "agent": crate::agent_activity::agent_schema()
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(arguments: Value) -> Result<Option<Change>> {
        match arguments {
            Value::Object(arguments) => parse_arguments(arguments),
            _ => unreachable!("test arguments are objects"),
        }
    }

    #[test]
    fn parses_a_project_switch_beside_an_engine_switch() -> Result<()> {
        assert_eq!(parse(json!({}))?, None);
        assert_eq!(
            parse(json!({"project": "/work/groundsector-props"}))?,
            Some(Change {
                engine: None,
                project: Some(Project::Folder(PathBuf::from("/work/groundsector-props"))),
            })
        );
        assert_eq!(
            parse(json!({"project": null, "engine_worktree": null}))?,
            Some(Change {
                engine: Some(Engine::Own),
                project: Some(Project::Configured),
            })
        );
        Ok(())
    }

    #[test]
    fn refuses_a_relative_project_or_an_unknown_argument() {
        let relative = parse(json!({"project": "../groundsector"})).unwrap_err();
        assert!(
            relative
                .to_string()
                .contains("project must be an absolute path")
        );
        assert!(parse(json!({"projects": "/work"})).is_err());
        assert!(parse(json!({"project": 3})).is_err());
    }
}

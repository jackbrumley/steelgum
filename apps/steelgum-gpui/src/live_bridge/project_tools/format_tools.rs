//! MCP tools that bring a project's files up to the current formats:
//! `steelgum_upgrade_project` raises every file to its kind's current
//! version, and `steelgum_adopt_assets` gives a folder's files `.uid`
//! sidecars. They call `steelgum::kinds::upgrade_project` and
//! `steelgum::identity::files::adopt_files`, as `steelgum --upgrade-project`,
//! `steelgum --adopt-files` and the editor's `project.upgrade` do.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::identity::files::adopt_files;
use steelgum::kinds::upgrade_project;

pub(in crate::live_bridge) const UPGRADE_PROJECT_TOOL: &str = "steelgum_upgrade_project";
pub(in crate::live_bridge) const ADOPT_ASSETS_TOOL: &str = "steelgum_adopt_assets";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpgradeArgs {
    #[serde(default)]
    dry_run: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdoptArgs {
    folder: PathBuf,
    #[serde(default)]
    dry_run: bool,
}

/// Whether `name` is one of the format tools.
pub(super) fn handles(name: &str) -> bool {
    [UPGRADE_PROJECT_TOOL, ADOPT_ASSETS_TOOL].contains(&name)
}

/// Run a format tool, or return `None` for another tool's name.
pub(super) fn call(name: &str, arguments: Value, root: Result<&Path>) -> Option<Result<Value>> {
    use super::parse;
    Some(match name {
        UPGRADE_PROJECT_TOOL => parse(arguments).and_then(|args| upgrade(root?, &args)),
        ADOPT_ASSETS_TOOL => parse(arguments).and_then(|args| adopt(root?, &args)),
        _ => return None,
    })
}

/// The Agent Access activity line for a run that wrote files.
pub(super) fn summary(name: &str, value: &Value) -> Option<String> {
    if value["dry_run"] != false {
        return None;
    }
    let count = |field: &str| value[field].as_array().map_or(0, Vec::len);
    match name {
        UPGRADE_PROJECT_TOOL if count("files") + count("sidecars") > 0 => Some(format!(
            "Upgraded {} project file(s) and wrote {} sidecar(s)",
            count("files"),
            count("sidecars")
        )),
        ADOPT_ASSETS_TOOL if count("adopted") > 0 => {
            Some(format!("Gave {} file(s) a .uid sidecar", count("adopted")))
        }
        _ => None,
    }
}

fn upgrade(root: &Path, args: &UpgradeArgs) -> Result<Value> {
    let dependencies = crate::setup::saved_context()?;
    let upgrade = upgrade_project(root, args.dry_run, &dependencies)
        .with_context(|| format!("Could not upgrade {}", root.display()))?;
    let mut value = serde_json::to_value(&upgrade)?;
    value["note"] = json!(if args.dry_run {
        "Nothing was written. Call again with dry_run false to write exactly this plan; it is refused if a file changed since."
    } else {
        "The files were written in one batch and an open Steelgum window reloads them. Review the change with Git before committing it."
    });
    Ok(value)
}

fn adopt(root: &Path, args: &AdoptArgs) -> Result<Value> {
    let adoption = adopt_files(root, &args.folder, args.dry_run)
        .with_context(|| format!("Could not adopt the files in {}", args.folder.display()))?;
    Ok(serde_json::to_value(adoption)?)
}

pub(super) fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": UPGRADE_PROJECT_TOOL,
            "description": "Raise every authored file of the project to its kind's current format version, as one change: steelgum.json first (its uuid is the namespace of every derived record UUID), then scenes, materials, playtest routes, preview models, clips, data documents of a registered kind and the game ledger. Records that existed before get UUIDs derived from the project UUID and their labels, so every branch writes the same bytes, and references become UUIDs. Every result must load before anything is written; then the changed files are written in one stale-checked batch, with the .uid sidecars that migrated file references need. Call with dry_run true first: it returns each file with its kind, from and to versions and the count of records given a UUID, plus the sidecars to write. Loaders refuse older files with an error naming this upgrade. A second run changes nothing.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "properties": {
                    "dry_run": {"type": "boolean", "description": "Plan and check without writing. Defaults to false."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
        json!({
            "name": ADOPT_ASSETS_TOOL,
            "description": "Give every file in a project folder, and the folders below it, a .uid sidecar with a new UUID, so authored data can refer to it by UUID. Files that already have one, sidecars, hidden files and Steelgum's own formats (which keep their UUID inside the file) are skipped and counted. Every sidecar in the project is checked first. A dry run lists the files and provisional UUIDs; a real run mints others.",
            "inputSchema": {
                "type": "object", "additionalProperties": false,
                "required": ["folder"],
                "properties": {
                    "folder": {"type": "string", "minLength": 1, "description": "A project-relative folder, or \".\" for the whole project."},
                    "dry_run": {"type": "boolean", "description": "List the files without writing. Defaults to false."}
                }
            },
            "annotations": {"readOnlyHint": false, "idempotentHint": true, "openWorldHint": false},
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::{ProjectContext, call as call_tool};
    use super::*;

    fn run(context: &ProjectContext, name: &str, arguments: Value) -> Result<Value> {
        let Value::Object(arguments) = arguments else {
            anyhow::bail!("arguments must be an object");
        };
        call_tool(name, arguments, context).context("a project tool")?
    }

    #[test]
    fn upgrades_a_project_and_adopts_its_assets() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?;
        std::fs::create_dir_all(root.join("scenes"))?;
        std::fs::create_dir_all(root.join("assets"))?;
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"version": 1, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Old", "scene": "scenes/room.json", "runner": null, "assets": null}"#,
        )?;
        std::fs::write(
            root.join("scenes/room.json"),
            r#"{"version": 5, "objects": []}"#,
        )?;
        std::fs::write(root.join("assets/rock.png"), "png")?;
        let context = ProjectContext::at(&root, &root.join("state"));
        let planned = run(&context, UPGRADE_PROJECT_TOOL, json!({"dry_run": true}))?;
        assert_eq!(
            planned["files"].as_array().map(Vec::len),
            Some(2),
            "{planned}"
        );
        assert_eq!(summary(UPGRADE_PROJECT_TOOL, &planned), None);
        let done = run(&context, UPGRADE_PROJECT_TOOL, json!({}))?;
        assert_eq!(
            summary(UPGRADE_PROJECT_TOOL, &done).as_deref(),
            Some("Upgraded 2 project file(s) and wrote 0 sidecar(s)")
        );
        let again = run(&context, UPGRADE_PROJECT_TOOL, json!({}))?;
        assert_eq!(again["files"], json!([]));

        let adopted = run(&context, ADOPT_ASSETS_TOOL, json!({"folder": "assets"}))?;
        assert_eq!(adopted["adopted"][0]["file"], "assets/rock.png");
        assert!(root.join("assets/rock.png.uid").is_file());
        assert!(run(&context, ADOPT_ASSETS_TOOL, json!({})).is_err());
        Ok(())
    }
}

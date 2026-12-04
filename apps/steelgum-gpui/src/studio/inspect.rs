//! `steelgum_inspect_asset` and `steelgum --inspect-asset`: what a glTF
//! model contains, from `steelgum_model::inspect`.

use std::ffi::OsString;
use std::path::Path;

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::project::resolve_project_path;
use steelgum_model::Model;
use steelgum_model::inspect::{InspectOptions, inspect};

pub(crate) const TOOL: &str = "steelgum_inspect_asset";
pub(crate) const CLI_FLAG: &str = "--inspect-asset";
const USAGE: &str = "Usage: steelgum --inspect-asset MODEL.glb [--joints-only] [--joint NAME]";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectArgs {
    asset: std::path::PathBuf,
    #[serde(default)]
    joints_only: bool,
    joint: Option<String>,
}

/// Inspect a project-relative model for the MCP tool.
pub(crate) fn call(root: &Path, arguments: Value) -> Result<Value> {
    let args: InspectArgs = serde_json::from_value(arguments)?;
    let path = resolve_project_path(root, &args.asset)?;
    let mut report = report(
        &path,
        InspectOptions {
            joints_only: args.joints_only,
            joint: args.joint,
        },
    )?;
    report["asset"] = json!(args.asset);
    Ok(report)
}

fn report(path: &Path, options: InspectOptions) -> Result<Value> {
    let extension = path.extension().and_then(|extension| extension.to_str());
    ensure!(
        matches!(extension, Some("glb" | "gltf")),
        "{} is not a .glb or .gltf file",
        path.display()
    );
    if let Some(joint) = &options.joint {
        ensure!(!joint.is_empty(), "joint cannot be empty");
    }
    let model = Model::load(path)?;
    Ok(serde_json::to_value(inspect(&model, &options)?)?)
}

/// `steelgum --inspect-asset PATH [--joints-only] [--joint NAME]`, printing JSON.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let mut path = None;
    let mut options = InspectOptions::default();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--joints-only") => options.joints_only = true,
            Some("--joint") => {
                let name = arguments.next().context(USAGE)?;
                options.joint = Some(name.to_str().context("--joint must be UTF-8")?.to_owned());
            }
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(());
            }
            _ if path.is_none() => path = Some(std::path::PathBuf::from(argument)),
            _ => bail!(USAGE),
        }
    }
    let path = path.context(USAGE)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report(&path, options)?)?
    );
    Ok(())
}

pub(crate) fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": "Report what a .glb or .gltf model contains: overall and per-mesh bounds in the rest pose, meshes with their primitives and materials, materials, the skeleton (every joint with its parent, children, depth, rest transform relative to its parent, model-space head, rotation, tail and length, and how many vertices it weighs most on), skins with their joints and any unweighted joints, animation clips with durations and the joints they move, and morph targets. Positions are in metres in the model's own space; quaternions are [x, y, z, w]. The report can be large: use joints_only for the skeleton alone, or joint for one joint and those below it.",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["asset"],
            "properties": {
                "asset": {"type": "string", "minLength": 1, "description": "Project-relative .glb or .gltf file."},
                "joints_only": {"type": "boolean", "description": "Report only the skeleton."},
                "joint": {"type": "string", "minLength": 1, "description": "Report only this joint and the joints below it."}
            }
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/steelgum-model/fixtures"
    );

    #[test]
    fn inspects_a_project_model_and_filters_to_one_joint() -> Result<()> {
        let root = Path::new(FIXTURES).canonicalize()?;
        let full = call(&root, json!({"asset": "column.glb"}))?;
        assert_eq!(full["asset"], "column.glb");
        assert_eq!(full["skeleton"]["joint_count"], 3);
        assert_eq!(full["animations"][0]["name"], "Bend");
        let head = call(&root, json!({"asset": "column.glb", "joint": "head"}))?;
        assert_eq!(head["skeleton"]["joints"].as_array().map(Vec::len), Some(1));
        assert!(head.get("meshes").is_none());
        let error = call(&root, json!({"asset": "column.clip.json"})).unwrap_err();
        assert!(error.to_string().contains("not a .glb"), "{error}");
        assert!(call(&root, json!({"asset": "../outside.glb"})).is_err());
        Ok(())
    }
}

//! `steelgum_rebuild_skeleton` and `steelgum --rebuild-skeleton`: rebuild a skinned
//! asset's joint hierarchy from a reference skeleton, with
//! `steelgum_model::rebuild_skeleton`, and write the result as a new GLB.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::project::resolve_project_path;
use steelgum_model::Model;
use steelgum_model::rebuild_skeleton::{MAX_BIND_ERROR, rebuild_skeleton};

pub(crate) const TOOL: &str = "steelgum_rebuild_skeleton";
pub(crate) const CLI_FLAG: &str = "--rebuild-skeleton";
const USAGE: &str = "Usage: steelgum --rebuild-skeleton ASSET.glb --skeleton REFERENCE.glb (--output OUT.glb [--overwrite] | --dry-run)";
/// Larger files are almost certainly not a game model; `Model::load` uses the same limit.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RebuildSkeletonArgs {
    asset: PathBuf,
    skeleton: PathBuf,
    output: Option<PathBuf>,
    #[serde(default)]
    dry_run: bool,
    #[serde(default)]
    overwrite: bool,
}

/// Rebuild a project asset's skeleton for the MCP tool. The output must lie inside the project.
pub(crate) fn call(root: &Path, arguments: Value) -> Result<Value> {
    let args: RebuildSkeletonArgs = serde_json::from_value(arguments)?;
    let asset = resolve_project_path(root, &args.asset)?;
    let skeleton = resolve_project_path(root, &args.skeleton)?;
    let output = match (&args.output, args.dry_run) {
        (Some(output), _) => Some(project_output(root, output)?),
        (None, true) => None,
        (None, false) => bail!("Give an output path, or dry_run to only report"),
    };
    let mut report = run(
        &asset,
        &skeleton,
        output.as_deref().filter(|_| !args.dry_run),
        args.overwrite,
    )?;
    report["asset"] = json!(args.asset);
    report["skeleton"] = json!(args.skeleton);
    report["output"] = json!(args.output);
    Ok(report)
}

/// A new file's place inside the project: its folder must exist there.
fn project_output(root: &Path, output: &Path) -> Result<PathBuf> {
    ensure!(
        output
            .extension()
            .is_some_and(|extension| extension == "glb"),
        "The output {} must be a .glb file",
        output.display()
    );
    let name = output
        .file_name()
        .with_context(|| format!("The output {} has no file name", output.display()))?;
    let folder = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => resolve_project_path(root, parent)
            .with_context(|| {
                format!(
                    "The output folder {} must exist inside the project",
                    parent.display()
                )
            })?,
        _ => resolve_project_path(root, Path::new("."))?,
    };
    Ok(folder.join(name))
}

/// Rebuild `asset`'s skeleton from `skeleton`'s hierarchy, writing `output` when given.
fn run(asset: &Path, skeleton: &Path, output: Option<&Path>, overwrite: bool) -> Result<Value> {
    for path in [asset, skeleton] {
        let extension = path.extension().and_then(|extension| extension.to_str());
        ensure!(
            matches!(extension, Some("glb" | "gltf")),
            "{} is not a .glb or .gltf file",
            path.display()
        );
    }
    let size = std::fs::metadata(asset)
        .with_context(|| format!("Could not read {}", asset.display()))?
        .len();
    ensure!(
        size <= MAX_FILE_BYTES,
        "{} is {size} bytes; models over {MAX_FILE_BYTES} bytes are not read",
        asset.display()
    );
    let bytes =
        std::fs::read(asset).with_context(|| format!("Could not read {}", asset.display()))?;
    let reference = Model::load(skeleton)?;
    let result = rebuild_skeleton(&bytes, &reference)
        .with_context(|| format!("Rebuilding the skeleton of {}", asset.display()))?;
    ensure!(
        result.report.bind_pose_error <= f64::from(MAX_BIND_ERROR),
        "The rebuilt bind pose moves vertices {} m, over the {MAX_BIND_ERROR} m limit; nothing was written",
        result.report.bind_pose_error
    );
    let written = match output {
        Some(output) => {
            ensure!(
                overwrite || !output.exists(),
                "{} already exists; pass overwrite to replace it",
                output.display()
            );
            // Write beside the target and rename, so a failed write never leaves half a file.
            let staging = output.with_extension("glb.partial");
            std::fs::write(&staging, &result.glb)
                .with_context(|| format!("Could not write {}", staging.display()))?;
            std::fs::rename(&staging, output)
                .with_context(|| format!("Could not write {}", output.display()))?;
            true
        }
        None => false,
    };
    Ok(json!({
        "written": written,
        "bytes": result.glb.len(),
        "report": result.report,
    }))
}

/// `steelgum --rebuild-skeleton ASSET --skeleton REFERENCE (--output OUT [--overwrite] | --dry-run)`, printing JSON.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let mut asset = None;
    let (mut skeleton, mut output) = (None, None);
    let (mut dry_run, mut overwrite) = (false, false);
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--skeleton") => skeleton = Some(PathBuf::from(arguments.next().context(USAGE)?)),
            Some("--output") => output = Some(PathBuf::from(arguments.next().context(USAGE)?)),
            Some("--dry-run") => dry_run = true,
            Some("--overwrite") => overwrite = true,
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(());
            }
            _ if asset.is_none() => asset = Some(PathBuf::from(argument)),
            _ => bail!(USAGE),
        }
    }
    let (asset, skeleton) = (asset.context(USAGE)?, skeleton.context(USAGE)?);
    ensure!(dry_run != output.is_some(), USAGE);
    if let Some(output) = &output {
        ensure!(
            output
                .extension()
                .is_some_and(|extension| extension == "glb"),
            "The output {} must be a .glb file",
            output.display()
        );
    }
    let report = run(&asset, &skeleton, output.as_deref(), overwrite)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

/// The activity log line for a skeleton rebuild, written or planned.
pub(crate) fn summary(name: &str, value: &Value) -> Option<String> {
    (name == TOOL).then(|| {
        let (asset, skeleton) = (
            value["asset"].as_str().unwrap_or("an asset"),
            value["skeleton"].as_str().unwrap_or("a skeleton"),
        );
        match value["output"]
            .as_str()
            .filter(|_| value["written"] == true)
        {
            Some(output) => format!("Rebuilt the skeleton of {asset} from {skeleton} as {output}"),
            None => format!("Planned rebuilding the skeleton of {asset} from {skeleton}"),
        }
    })
}

pub(crate) fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": "Rebuild a skinned GLB's joint hierarchy from a reference skeleton GLB, matching joints by name, and write the result as a new GLB. Use it on a flat rig, whose joints are all roots, so local-space clips (a .clip.json file or a GLB animation made for the reference) animate it. The mesh, weights, materials and textures are kept, and new inverse bind matrices keep the bind pose where it was. A rotation or offset between the reference and the asset, such as a half turn, is fitted from the matched joints and kept on a SkeletonAlignment node above the root joints. Reports the matched, unmatched and reference-only joints, the alignment, how far the aligned reference joints sit from the asset's own (joint_fit), and bind_pose_error, the largest rest-pose vertex movement in metres. Nothing is written when that exceeds 0.0001 m. Use dry_run to report without writing. The asset's own clips must not animate its joints.",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["asset", "skeleton"],
            "properties": {
                "asset": {"type": "string", "minLength": 1, "description": "Project-relative skinned .glb whose skeleton to rebuild."},
                "skeleton": {"type": "string", "minLength": 1, "description": "Project-relative .glb or .gltf whose skin defines the reference hierarchy."},
                "output": {"type": "string", "minLength": 1, "description": "Project-relative .glb to write, in a folder that exists inside the project. Required unless dry_run."},
                "dry_run": {"type": "boolean", "description": "Report the joint matches, alignment and bind-pose error without writing."},
                "overwrite": {"type": "boolean", "description": "Replace output if it exists."}
            }
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/steelgum-model/fixtures"
    );

    fn project() -> Result<tempfile::TempDir> {
        let folder = tempfile::tempdir()?;
        for name in ["column.glb", "column-flat.glb"] {
            std::fs::copy(Path::new(FIXTURES).join(name), folder.path().join(name))?;
        }
        std::fs::create_dir(folder.path().join("out"))?;
        Ok(folder)
    }

    #[test]
    fn a_dry_run_reports_and_a_run_writes_inside_the_project() -> Result<()> {
        let folder = project()?;
        let root = folder.path();
        let args = json!({"asset": "column-flat.glb", "skeleton": "column.glb", "dry_run": true});
        let dry = call(root, args)?;
        assert_eq!(dry["written"], false);
        assert!(summary(TOOL, &dry).unwrap().starts_with("Planned"));
        assert_eq!(dry["report"]["matched"].as_array().map(Vec::len), Some(3));
        assert_eq!(dry["report"]["roots_after"], 1);
        assert!(!root.join("out/column.glb").exists());

        let args = json!({"asset": "column-flat.glb", "skeleton": "column.glb", "output": "out/column.glb"});
        let written = call(root, args.clone())?;
        assert_eq!(written["written"], true);
        assert!(summary(TOOL, &written).unwrap().contains("out/column.glb"));
        let model = Model::load(&root.join("out/column.glb"))?;
        assert_eq!(model.skeleton()?.joints()[2].parent, Some(1));
        let again = call(root, args).unwrap_err().to_string();
        assert!(again.contains("pass overwrite"), "{again}");
        Ok(())
    }

    #[test]
    fn the_output_must_be_a_glb_inside_the_project() -> Result<()> {
        let folder = project()?;
        let root = folder.path();
        let call_with = |output: &str| {
            call(
                root,
                json!({"asset": "column-flat.glb", "skeleton": "column.glb", "output": output}),
            )
            .unwrap_err()
            .to_string()
        };
        assert!(call_with("../escape.glb").contains("inside the project"));
        assert!(call_with("missing/column.glb").contains("must exist inside the project"));
        assert!(call_with("out/column.gltf").contains("must be a .glb"));
        let error = call(
            root,
            json!({"asset": "column-flat.glb", "skeleton": "column.glb"}),
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("dry_run"), "{error}");
        Ok(())
    }
}

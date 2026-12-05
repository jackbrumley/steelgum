//! `steelgum_run_recipe`, `steelgum --run-recipe` and the editor's
//! `recipe.run`: run a `steelgum.recipe` document in headless Blender with
//! `steelgum_blender`, or plan it with `dry_run`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::job::JobControl;
use steelgum_blender::{Request, plan};
use steelgum_platform::error_chain::ErrorChain;

use steelgum::dependencies::{self, DependencyId};

pub(crate) const TOOL: &str = "steelgum_run_recipe";
pub(crate) const CLI_FLAG: &str = "--run-recipe";
pub(crate) const USAGE: &str =
    "steelgum --run-recipe [--project PATH] [--dry-run] [--overwrite] RECIPE.json";
/// The per-user folder under the state folder that keeps each run's log and previews.
const RUNS_FOLDER: &str = "recipe-runs";

/// What to run.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecipeArgs {
    /// The project-relative recipe document.
    pub(crate) recipe: PathBuf,
    #[serde(default)]
    pub(crate) dry_run: bool,
    #[serde(default)]
    pub(crate) overwrite: bool,
}

/// Where to look for Blender, with the paths from Settings → Setup read
/// at every run so a changed setting applies at once.
fn dependency_context() -> Result<dependencies::Context> {
    crate::setup::context(&crate::setup::saved_overrides()?, None)
}

/// Plan or run a recipe. MCP, the command line and the editor call this.
pub(crate) fn execute(
    root: &Path,
    state: &Path,
    args: &RecipeArgs,
    control: &JobControl,
) -> Result<Value> {
    let context = dependency_context()?;
    if args.dry_run {
        let planned = plan(root, &args.recipe, args.overwrite)?;
        let found = match dependencies::locate(DependencyId::Blender, &context) {
            Ok(blender) => json!({"found": true, "path": blender.path, "version": blender.version}),
            Err(error) => json!({"found": false, "problem": ErrorChain(&error).to_string()}),
        };
        return Ok(json!({"dry_run": true, "plan": planned, "blender": found}));
    }
    let runs = state.join(RUNS_FOLDER);
    let report = steelgum_blender::run(
        &Request {
            root,
            recipe: &args.recipe,
            overwrite: args.overwrite,
            dependencies: &context,
            runs: &runs,
        },
        control,
    )
    .with_context(|| format!("The recipe {} did not run", args.recipe.display()))?;
    let mut value = serde_json::to_value(report)?;
    value["dry_run"] = json!(false);
    Ok(value)
}

/// The MCP tool.
pub(crate) fn call(root: &Path, state: &Path, arguments: Value) -> Result<Value> {
    let args: RecipeArgs = serde_json::from_value(arguments)?;
    execute(root, state, &args, &JobControl::default())
}

/// `steelgum --run-recipe [--project PATH] [--dry-run] [--overwrite] RECIPE`, printing JSON.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let (mut project, mut recipe) = (None, None);
    let (mut dry_run, mut overwrite) = (false, false);
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--project") => project = Some(PathBuf::from(arguments.next().context(USAGE)?)),
            Some("--dry-run") => dry_run = true,
            Some("--overwrite") => overwrite = true,
            Some("--help" | "-h") => {
                println!("{USAGE}");
                return Ok(());
            }
            _ if recipe.is_none() => recipe = Some(PathBuf::from(argument)),
            _ => bail!(USAGE),
        }
    }
    let recipe = recipe.context(USAGE)?;
    let folder = match project {
        Some(folder) => folder,
        None => std::env::current_dir().context("Could not read the current folder")?,
    };
    let root = folder
        .canonicalize()
        .with_context(|| format!("Could not open the project {}", folder.display()))?;
    let state = crate::user_dirs::state().context("No Steelgum state folder is available")?;
    let args = RecipeArgs {
        recipe,
        dry_run,
        overwrite,
    };
    let report = execute(&root, &state, &args, &JobControl::default())?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

/// The activity log line for a recipe run.
pub(crate) fn summary(name: &str, value: &Value) -> Option<String> {
    (name == TOOL).then(|| {
        let recipe = value["recipe"]
            .as_str()
            .or_else(|| value["plan"]["recipe"].as_str())
            .unwrap_or("a recipe");
        match value["written"].as_array() {
            Some(written) => format!("Ran {recipe} and wrote {} files", written.len()),
            None => format!("Planned {recipe}"),
        }
    })
}

pub(crate) fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": "Run a steelgum.recipe document in headless Blender and write its outputs into the project. A recipe names one step (blockout, uv_unwrap, bake, decimate, lods, procedural_texture, decal, render_preview) with typed parameters; read its schema with steelgum_documents and write recipes with steelgum_edit_document. Outputs are new files: an existing output stops the run unless overwrite is set, and inputs are never changed. Each output is checked (models load with Steelgum's glTF reader, images have the promised size) before anything is written. Returns the written files with their triangle counts or image sizes, preview images of the outputs, the step's notes and the run folder with Blender's full log. dry_run validates the recipe and its inputs and lists the planned outputs and whether Blender was found, without running it. Blender 4.2 or newer is found by the setup check (the path in Settings → Setup, then PATH and the usual install places; see steelgum_status setup); the recipe's timeout_seconds limits the run.",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "required": ["recipe"],
            "properties": {
                "recipe": {"type": "string", "minLength": 1, "description": "Project-relative recipe file, listed in steelgum.json data_documents with kind steelgum.recipe."},
                "dry_run": {"type": "boolean", "description": "Validate and list the planned outputs without running Blender."},
                "overwrite": {"type": "boolean", "description": "Replace outputs that already exist."}
            }
        },
        "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": false, "openWorldHint": false},
    })
}

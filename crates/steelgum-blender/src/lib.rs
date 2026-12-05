//! Runs Steelgum recipes (`steelgum::recipe`) in headless Blender.
//!
//! A run loads and checks the recipe, finds Blender through
//! [`steelgum::dependencies::locate`], writes
//! the step scripts shipped in this crate and a job file into a temporary
//! work folder, and starts
//! `blender --background --factory-startup --python-exit-code 1 --python
//! steelgum_recipe.py -- job.json` as a cancellable [`steelgum::job`] with
//! the recipe's timeout. Blender writes every output into the work folder
//! and a structured result. The runner checks that the outputs are exactly
//! the ones the recipe names, loads each model with `steelgum-model` and
//! checks each image, and only then publishes them into the project with
//! [`steelgum::file_edit::publish_files`]. Inputs are never changed. The
//! log and preview images are kept in a per-user runs folder.
//!
//! The MCP tool `steelgum_run_recipe`, `steelgum --run-recipe` and the
//! editor command `recipe.run` all call [`plan`] and [`run`].

use std::path::{Path, PathBuf};

use serde::Serialize;
use steelgum::dependencies;
use steelgum::kinds::NamedFiles;
use steelgum::recipe::{self, FileUse, Recipe};

mod outputs;
mod process;
mod run;
mod scripts;

pub use outputs::OutputFacts;
pub use run::run;

/// What to run, and where its files go.
pub struct Request<'a> {
    /// The project folder.
    pub root: &'a Path,
    /// The project-relative recipe file.
    pub recipe: &'a Path,
    /// Replace outputs that already exist. Without it, an existing output
    /// stops the run before Blender starts.
    pub overwrite: bool,
    /// Where to look for Blender: the path set in Settings → Setup, then
    /// `PATH` and the places its installers use. `steelgum::dependencies`
    /// finds it and checks the minimum version.
    pub dependencies: &'a dependencies::Context,
    /// The per-user folder that keeps each run's log and previews.
    pub runs: &'a Path,
}

/// What a recipe will read and write, worked out without Blender.
#[derive(Clone, Debug, Serialize)]
pub struct Plan {
    pub recipe: PathBuf,
    pub label: String,
    pub step: &'static str,
    pub timeout_seconds: u32,
    pub inputs: Vec<FileUse>,
    pub outputs: Vec<PlannedOutput>,
    #[serde(skip)]
    pub(crate) document: Recipe,
}

/// One output and whether the run creates or replaces it.
#[derive(Clone, Debug, Serialize)]
pub struct PlannedOutput {
    #[serde(flatten)]
    pub file: FileUse,
    pub action: OutputAction,
    #[serde(skip)]
    pub(crate) previous: Option<Vec<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputAction {
    Create,
    Replace,
}

/// Why a recipe did not run, or ran and was not published.
#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Recipe(#[from] recipe::RecipeError),
    #[error("{path} ({pointer}) already exists; pass overwrite to replace it")]
    OutputExists { path: PathBuf, pointer: String },
    #[error("could not read the project file {path}")]
    ReadFile {
        path: PathBuf,
        source: Box<steelgum::project::ProjectError>,
    },
    #[error(transparent)]
    Locate(Box<dependencies::NeedsSetup>),
    #[error("could not prepare the run's work folder")]
    Work(#[source] std::io::Error),
    #[error("could not start Blender at {path}")]
    Start {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("the run was cancelled; nothing was written to the project")]
    Cancelled,
    #[error(
        "Blender ran past the recipe's timeout of {seconds} s and was stopped; nothing was written. Log: {log}\n{tail}"
    )]
    TimedOut {
        seconds: u32,
        log: PathBuf,
        tail: String,
    },
    #[error("Blender exited ({status}) without a result. Log: {log}\n{tail}")]
    NoResult {
        status: String,
        log: PathBuf,
        tail: String,
    },
    #[error("Blender's result could not be read. Log: {log}")]
    Result {
        log: PathBuf,
        source: recipe::exchange::ResultError,
    },
    #[error("the {step} step failed: {message}. Log: {log}\n{tail}")]
    StepFailed {
        step: &'static str,
        message: String,
        log: PathBuf,
        tail: String,
    },
    #[error("the step script did not write {path}, which the recipe names at {pointer}")]
    MissingOutput { path: PathBuf, pointer: String },
    #[error("the step script reported {0}, which the recipe does not name")]
    UnexpectedOutput(String),
    #[error("the output {path} {problem}; nothing was written")]
    InvalidOutput { path: PathBuf, problem: String },
    #[error("could not write the outputs into the project")]
    Publish(#[from] steelgum::file_edit::PublishError),
    #[error("could not keep the run's log and previews in {path}")]
    RunFolder {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Load and check a recipe, with every input present, and work out its
/// outputs. An existing output is an error unless `overwrite` is set.
pub fn plan(root: &Path, recipe_path: &Path, overwrite: bool) -> Result<Plan, RunError> {
    let document = recipe::load(root, recipe_path, NamedFiles::Check)?;
    let mut planned = Vec::new();
    for file in document.step.outputs() {
        let previous = match steelgum::project::resolve_project_path(root, &file.path) {
            Err(_) if !root.join(&file.path).exists() => None,
            Err(source) => {
                return Err(RunError::ReadFile {
                    path: file.path,
                    source: Box::new(source),
                });
            }
            Ok(_) if !overwrite => {
                return Err(RunError::OutputExists {
                    path: file.path,
                    pointer: file.pointer,
                });
            }
            Ok(existing) => Some(
                std::fs::read(&existing).map_err(|error| RunError::ReadFile {
                    path: file.path.clone(),
                    source: Box::new(steelgum::project::ProjectError::Read {
                        path: existing.clone(),
                        source: error,
                    }),
                })?,
            ),
        };
        planned.push(PlannedOutput {
            action: match previous {
                Some(_) => OutputAction::Replace,
                None => OutputAction::Create,
            },
            file,
            previous,
        });
    }
    Ok(Plan {
        recipe: recipe_path.to_owned(),
        label: document.label.clone(),
        step: document.step.name(),
        timeout_seconds: document.timeout_seconds,
        inputs: document.step.inputs(),
        outputs: planned,
        document,
    })
}

/// One output the run wrote into the project.
#[derive(Clone, Debug, Serialize)]
pub struct WrittenOutput {
    pub path: PathBuf,
    pub pointer: String,
    pub action: OutputAction,
    pub bytes: u64,
    pub facts: OutputFacts,
}

/// An image to look at: a preview of an output, or an image output itself.
#[derive(Clone, Debug, Serialize)]
pub struct Capture {
    pub label: String,
    /// An absolute PNG path.
    pub png_path: PathBuf,
}

/// What a finished run wrote and showed.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    #[serde(flatten)]
    pub plan: Plan,
    pub blender: dependencies::Found,
    pub written: Vec<WrittenOutput>,
    /// Previews the step rendered, then each image output.
    pub captures: Vec<Capture>,
    /// Facts the step script reported, such as triangle counts.
    pub notes: Vec<String>,
    /// The run's folder: Blender's full log and the previews.
    pub run_folder: PathBuf,
    pub seconds: f64,
}

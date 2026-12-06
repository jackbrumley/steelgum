//! The files a recipe run passes between Steelgum and a step script: the
//! job Steelgum writes for the script, and the result the script writes
//! back. They live only for one run, in its work folder.
//!
//! Both are exchange kinds, `steelgum.recipe-job` and
//! `steelgum.recipe-result`. The script and Steelgum ship together, so
//! either side refuses any version but its own.

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::Recipe;
use crate::kinds::{
    EngineKind, KindContext, KindError, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};

/// What a step script is asked to do.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Job {
    kind: String,
    version: u32,
    pub recipe: Recipe,
    /// Every path the recipe names, project-relative as written, to the
    /// absolute file the script reads or writes: the project file for an
    /// input, a file in the work folder for an output.
    pub files: BTreeMap<String, PathBuf>,
    /// The folder for preview images of the outputs.
    pub previews: PathBuf,
    /// Where the script writes its result.
    pub result: PathBuf,
}

impl Job {
    pub fn new(
        recipe: Recipe,
        files: BTreeMap<String, PathBuf>,
        previews: PathBuf,
        result: PathBuf,
    ) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            recipe,
            files,
            previews,
            result,
        }
    }
}

impl EngineKind for Job {
    const ID: KindId = KindId::new("steelgum.recipe-job");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Recipe job";
    const DESCRIPTION: &'static str = "What a recipe step script is asked to do: the recipe, the file each of its paths reads or writes, and where previews and the result go.";
    const LOCATION: Location = Location::Exchange(
        "job.json in a recipe run's work folder, written by the editor and read by the step script in headless Blender",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

/// What a step script reports.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepResult {
    kind: String,
    version: u32,
    pub outcome: Outcome,
}

impl EngineKind for StepResult {
    const ID: KindId = KindId::new("steelgum.recipe-result");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Recipe result";
    const DESCRIPTION: &'static str = "How a recipe step script's run ended: the outputs, previews and notes it wrote, or why it failed.";
    const LOCATION: Location = Location::Exchange(
        "the job's result file, written by the step script and read by the editor",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

/// How a step script's run ended.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
    Succeeded {
        /// The project-relative outputs the script wrote, as the recipe names them.
        outputs: Vec<String>,
        /// Images of the outputs, in the previews folder.
        previews: Vec<PreviewImage>,
        /// Facts about the outputs, such as triangle counts.
        notes: Vec<String>,
    },
    Failed {
        /// Why the step failed, in the script's words.
        error: String,
    },
}

/// One preview image a script rendered.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewImage {
    /// What the image shows, such as an output's path.
    pub label: String,
    /// A file name inside the previews folder.
    pub file: String,
}

/// Read a step script's result. A result of another version, or without
/// its header, is refused.
pub fn parse_result(text: &str) -> Result<Outcome, KindError> {
    crate::kinds::read_exchange::<StepResult>(text.as_bytes()).map(|result| result.outcome)
}

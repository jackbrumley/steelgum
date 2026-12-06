//! The files a recipe run passes between Steelgum and a step script: the
//! job Steelgum writes for the script, and the result the script writes
//! back. They live only for one run, in its work folder.
//!
//! Both carry the file header. The script and Steelgum ship together, so
//! either side refuses any version but its own.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Recipe;
use crate::kinds::FileHeader;

pub const JOB_KIND: &str = "steelgum.recipe-job";
pub const RESULT_KIND: &str = "steelgum.recipe-result";
/// The job and result version both sides of a run speak.
pub const EXCHANGE_VERSION: u32 = 1;

/// What a step script is asked to do.
#[derive(Debug, Serialize)]
pub struct Job<'a> {
    pub kind: &'static str,
    pub version: u32,
    pub recipe: &'a Recipe,
    /// Every path the recipe names, project-relative as written, to the
    /// absolute file the script reads or writes: the project file for an
    /// input, a file in the work folder for an output.
    pub files: BTreeMap<String, PathBuf>,
    /// The folder for preview images of the outputs.
    pub previews: PathBuf,
    /// Where the script writes its result.
    pub result: PathBuf,
}

impl<'a> Job<'a> {
    pub fn new(
        recipe: &'a Recipe,
        files: BTreeMap<String, PathBuf>,
        previews: PathBuf,
        result: PathBuf,
    ) -> Self {
        Self {
            kind: JOB_KIND,
            version: EXCHANGE_VERSION,
            recipe,
            files,
            previews,
            result,
        }
    }
}

/// What a step script reports.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResultFile {
    #[serde(rename = "kind")]
    _kind: String,
    #[serde(rename = "version")]
    _version: u32,
    outcome: Outcome,
}

/// How a step script's run ended.
#[derive(Clone, Debug, PartialEq, Deserialize)]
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
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewImage {
    /// What the image shows, such as an output's path.
    pub label: String,
    /// A file name inside the previews folder.
    pub file: String,
}

/// Why a result file is not a result Steelgum can read.
#[derive(Debug, thiserror::Error)]
pub enum ResultError {
    #[error("the step script's result is not JSON")]
    Json(#[source] serde_json::Error),
    #[error("the step script's result has no valid header")]
    Header(#[source] crate::kinds::HeaderError),
    #[error(
        "the step script wrote a {kind} version {version} result; this Steelgum reads {RESULT_KIND} version {EXCHANGE_VERSION}"
    )]
    Version { kind: String, version: u32 },
    #[error("the step script's result is malformed")]
    Shape(#[source] serde_json::Error),
}

/// Read a step script's result.
pub fn parse_result(text: &str) -> Result<Outcome, ResultError> {
    let value = crate::json_text::parse_value(text.as_bytes()).map_err(ResultError::Json)?;
    let header = FileHeader::read(&value).map_err(ResultError::Header)?;
    if header.kind != RESULT_KIND || header.version != EXCHANGE_VERSION {
        return Err(ResultError::Version {
            kind: header.kind,
            version: header.version,
        });
    }
    let file: ResultFile = serde_json::from_value(value).map_err(ResultError::Shape)?;
    Ok(file.outcome)
}

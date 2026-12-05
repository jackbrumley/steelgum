//! What a runner measured for each screenshot of a capture run.
//!
//! A runner that prints a game declaration writes [`RESULTS_FILE`] in the
//! capture directory beside the screenshots. Each screenshot carries the
//! game's published state at that frame and the frame-time statistics of
//! the frames leading up to it.

use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::frame_times::FrameTimes;
use steelgum_platform::error_chain::ErrorChain;

/// The results file in the capture directory.
pub const RESULTS_FILE: &str = "capture-results.json";
/// The results format this Steelgum reads and writes.
pub const RESULTS_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureResults {
    pub version: u32,
    pub screenshots: Vec<ScreenshotResult>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenshotResult {
    /// The screenshot's file stem.
    pub name: String,
    /// The game's declared state when the screenshot was taken.
    #[serde(default)]
    pub state: Map<String, Value>,
    /// Published state that broke the declaration, as `pointer: message`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state_problems: Vec<String>,
    /// The frames since the previous screenshot of the shot, after any warm-up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_times: Option<FrameTimes>,
}

impl CaptureResults {
    /// Read the results a runner wrote into `directory`.
    pub fn read(directory: &Path) -> Result<Self, String> {
        let path = directory.join(RESULTS_FILE);
        let text = std::fs::read_to_string(&path).map_err(|error| {
            format!("Could not read {}: {}", path.display(), ErrorChain(&error))
        })?;
        let results: Self = serde_json::from_str(&text)
            .map_err(|error| format!("Invalid {}: {}", path.display(), ErrorChain(&error)))?;
        if results.version != RESULTS_VERSION {
            return Err(format!(
                "{} has version {}; this Steelgum reads version {RESULTS_VERSION}",
                path.display(),
                results.version
            ));
        }
        Ok(results)
    }

    pub fn screenshot(&self, name: &str) -> Option<&ScreenshotResult> {
        self.screenshots.iter().find(|shot| shot.name == name)
    }
}

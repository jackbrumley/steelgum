//! What a runner measured for each screenshot of a capture run.
//!
//! A runner that prints a game declaration writes [`RESULTS_FILE`] in the
//! capture directory beside the screenshots. Each screenshot carries the
//! game's published state at that frame and the frame-time statistics of
//! the frames leading up to it, warnings about the image, such as a blank
//! frame, and, when the shot asked for one, its visibility report. The file is the exchange kind
//! `steelgum.capture-results`, read only by the build that wrote it.

use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::visibility::VisibilityReport;
use crate::frame_times::FrameTimes;
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

/// The results file in the capture directory.
pub const RESULTS_FILE: &str = "capture-results.json";

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureResults {
    kind: String,
    version: u32,
    pub screenshots: Vec<ScreenshotResult>,
}

impl EngineKind for CaptureResults {
    const ID: KindId = KindId::new("steelgum.capture-results");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Capture results";
    const DESCRIPTION: &'static str = "What a game runner measured for each screenshot of a capture run: published state, frame times, warnings and visibility reports.";
    const LOCATION: Location = Location::Exchange(
        "capture-results.json, written to the capture folder by a game runner and read by the editor",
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
    /// How long the frame that drew the screenshot took, in milliseconds,
    /// measured as the frame after the request, which renders it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture_frame_ms: Option<f64>,
    /// Problems with the image itself, such as a blank frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Which scene objects the frame shows, when the shot asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<VisibilityReport>,
}

impl CaptureResults {
    /// The results of one run, with the header, for the runner to write.
    pub fn new(screenshots: Vec<ScreenshotResult>) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            screenshots,
        }
    }

    /// Read the results a runner wrote into `directory`. Results from
    /// another Steelgum build are refused.
    pub fn read(directory: &Path) -> Result<Self, String> {
        let path = directory.join(RESULTS_FILE);
        let bytes = std::fs::read(&path).map_err(|error| {
            format!("Could not read {}: {}", path.display(), ErrorChain(&error))
        })?;
        crate::kinds::read_exchange(&bytes)
            .map_err(|error| format!("{} {}", path.display(), ErrorChain(&error)))
    }

    pub fn screenshot(&self, name: &str) -> Option<&ScreenshotResult> {
        self.screenshots.iter().find(|shot| shot.name == name)
    }
}

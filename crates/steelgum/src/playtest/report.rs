//! The JSON report a playtest runner prints, and the timeline Steelgum keeps from it.
//!
//! A runner prints a [`PrintedReport`], the exchange kind
//! `steelgum.playtest-report`: the [`Report`] with the header. Playtest run
//! history keeps the [`Report`] alone, inside its own per-user kind.

use std::path::PathBuf;

use super::scripted::PlaytestMode;
use super::trace::TraceEntry;
use crate::frame_times::FrameTimes;
use crate::kinds::{
    EngineKind, KindContext, KindError, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};
use crate::telemetry::{MAX_SCENE_EVENTS, SceneEvent};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Deserialize, JsonSchema, Serialize)]
pub struct Report {
    pub scene_sha256: String,
    pub ticks: u32,
    pub goal_reached: bool,
    pub events: Vec<TriggerEvent>,
    #[serde(
        default,
        deserialize_with = "read_scene_events",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub scene_events: Vec<SceneEvent>,
    #[serde(default)]
    pub scenes: Vec<VisitedScene>,
    #[serde(default)]
    pub transitions: Vec<SceneTransition>,
    #[serde(default)]
    pub assertions: Vec<Assertion>,
    /// The game's declared state when the route ended.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub state: Map<String, Value>,
    /// Published state that broke the game's declaration, as `pointer: message`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub state_problems: Vec<String>,
    /// Wall time of each simulated tick. A headless route renders nothing,
    /// so this is the cost of the game's own systems.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_times: Option<FrameTimes>,
    /// What a scripted route's run loaded; none in reports from older runners.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<PlaytestMode>,
    /// The per-tick state timeline, when the route or the runner asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline: Option<Vec<TraceEntry>>,
}

/// The report as a runner prints it on standard output, with the header.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
pub struct PrintedReport {
    kind: String,
    version: u32,
    #[serde(flatten)]
    pub report: Report,
}

impl EngineKind for PrintedReport {
    const ID: KindId = KindId::new("steelgum.playtest-report");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Playtest report";
    const DESCRIPTION: &'static str = "What a game runner observed while it played one playtest route: triggers, scene events, assertions, state and frame times.";
    const LOCATION: Location =
        Location::Exchange("printed on standard output by a game runner started with --playtest");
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

impl PrintedReport {
    /// The report with the header, for a runner to print.
    pub fn new(report: Report) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            report,
        }
    }

    /// Read the report a runner printed. A report from another Steelgum
    /// build is refused.
    pub fn read(output: &[u8]) -> Result<Report, KindError> {
        crate::kinds::read_exchange::<Self>(output).map(|printed| printed.report)
    }
}

fn read_scene_events<'de, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Vec<SceneEvent>, D::Error> {
    let mut events = Vec::<SceneEvent>::deserialize(decoder)?;
    events.retain(SceneEvent::is_valid);
    if events.len() > MAX_SCENE_EVENTS {
        events.drain(..events.len() - MAX_SCENE_EVENTS);
    }
    Ok(events)
}

#[derive(Debug, Deserialize, JsonSchema, Serialize)]
pub struct Assertion {
    pub id: String,
    pub label: String,
    pub passed: bool,
    pub detail: String,
    pub scene: Option<PathBuf>,
    pub object: Option<String>,
    /// The state key a state assertion tested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// The value or event count the assertion saw.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observed: Option<Value>,
    /// The tick at which a step's assertion was tested; none for the route's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick: Option<u32>,
}

#[derive(Debug, Deserialize, JsonSchema, Serialize)]
pub struct TriggerEvent {
    pub tick: u32,
    pub trigger: String,
    pub door: String,
    pub scene: Option<PathBuf>,
}

#[derive(Debug, Deserialize, JsonSchema, Serialize)]
pub struct VisitedScene {
    pub scene: PathBuf,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, Serialize)]
pub struct SceneTransition {
    pub tick: u32,
    pub from: PathBuf,
    pub exit: String,
    pub to: PathBuf,
    pub arrival: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn saved_reports_accept_a_missing_timeline_and_round_trip_scene_events() {
        let legacy = json!({
            "scene_sha256": "revision",
            "ticks": 48,
            "goal_reached": true,
            "events": []
        });
        let report: Report = serde_json::from_value(legacy.clone()).unwrap();
        assert!(report.scene_events.is_empty());

        let mut current = legacy;
        current["scene_events"] = json!([{
            "tick": 12,
            "scene": "scenes/room.json",
            "kind": "door-opened",
            "label": "Door opened",
            "object": "exit-door",
            "position": [1.0, 2.0, 3.0]
        }]);
        let report: Report = serde_json::from_value(current.clone()).unwrap();
        let serialized = serde_json::to_value(report).unwrap();
        assert_eq!(serialized["scene_events"], current["scene_events"]);
    }

    #[test]
    fn a_printed_report_reads_back_and_another_build_is_refused() {
        let report =
            json!({"scene_sha256": "revision", "ticks": 48, "goal_reached": true, "events": []});
        let report: Report = serde_json::from_value(report).unwrap();
        let printed = serde_json::to_vec(&PrintedReport::new(report)).unwrap();
        let read = PrintedReport::read(&printed).unwrap();
        assert_eq!((read.ticks, read.goal_reached), (48, true));
        let headerless =
            br#"{"scene_sha256": "revision", "ticks": 48, "goal_reached": true, "events": []}"#;
        let error = PrintedReport::read(headerless).unwrap_err();
        assert!(
            error.to_string().contains("Rebuild both programs"),
            "{error}"
        );
    }
}

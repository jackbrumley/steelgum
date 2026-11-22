use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use steelgum::telemetry::{MAX_SCENE_EVENTS, SceneEvent};

#[derive(Deserialize, Serialize)]
pub(super) struct Report {
    pub(super) scene_sha256: String,
    pub(super) ticks: u32,
    pub(super) goal_reached: bool,
    pub(super) events: Vec<TriggerEvent>,
    #[serde(
        default,
        deserialize_with = "read_scene_events",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub(super) scene_events: Vec<SceneEvent>,
    #[serde(default)]
    pub(super) scenes: Vec<VisitedScene>,
    #[serde(default)]
    pub(super) transitions: Vec<SceneTransition>,
    #[serde(default)]
    pub(super) assertions: Vec<Assertion>,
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

#[derive(Deserialize, Serialize)]
pub(super) struct Assertion {
    pub(super) id: String,
    pub(super) label: String,
    pub(super) passed: bool,
    pub(super) detail: String,
    pub(super) scene: Option<PathBuf>,
    pub(super) object: Option<String>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct TriggerEvent {
    pub(super) tick: u32,
    pub(super) trigger: String,
    pub(super) door: String,
    pub(super) scene: Option<PathBuf>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct VisitedScene {
    pub(super) scene: PathBuf,
    pub(super) sha256: String,
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct SceneTransition {
    pub(super) tick: u32,
    pub(super) from: PathBuf,
    pub(super) exit: String,
    pub(super) to: PathBuf,
    pub(super) arrival: String,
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
}

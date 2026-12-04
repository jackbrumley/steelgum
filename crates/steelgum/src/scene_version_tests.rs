//! Scene version 6: movers, interactables, `activate` triggers, the scene
//! environment and object lights arrived together, with one migration.

use crate::scene_ops::{SceneOp, apply_text};
use crate::{Scene, SceneError};

const ENVIRONMENT: &str = r#"{"sun": {"position": {"kind": "direction", "from": [1, 2, 1]},
    "color": [255, 255, 255], "illuminance": 8000, "shadows": true},
    "ambient": {"color": [255, 255, 255], "brightness": 100},
    "sky": {"kind": "color", "color": [100, 140, 200]}}"#;
const MOVER: &str =
    r#"{"kind": "lift", "axis": "y", "distance": 1, "speed": 1, "easing": "linear"}"#;
const LIGHT: &str = r#"{"kind": "point", "color": [255, 240, 220], "intensity": 800, "range": 8}"#;

/// One object carrying `field`, in a scene of `version`.
fn scene_with(version: u32, field: &str) -> String {
    format!(
        r#"{{"version": {version}, "objects": [
          {{"id": "door", "center": [0, 1, 0], "size": [2, 2, 0.2], "color": [1, 1, 1], "solid": true{field}}}
        ]}}"#
    )
}

#[test]
fn every_version_6_feature_needs_version_6() {
    let refused = [
        scene_with(5, &format!(r#", "mover": {MOVER}"#)),
        scene_with(5, &format!(r#", "light": {LIGHT}"#)),
        format!(r#"{{"version": 5, "environment": {ENVIRONMENT}, "objects": []}}"#),
    ];
    for text in refused {
        assert!(
            matches!(Scene::from_json(&text), Err(SceneError::LogicNeedsVersion)),
            "{text}"
        );
    }
    for text in [
        scene_with(6, &format!(r#", "mover": {MOVER}, "light": {LIGHT}"#)),
        format!(r#"{{"version": 6, "environment": {ENVIRONMENT}, "objects": []}}"#),
    ] {
        assert!(Scene::from_json(&text).is_ok(), "{text}");
    }
}

/// The migration: the first edit that adds any version 6 feature raises a
/// version 5 file to version 6 once, and every other object keeps its text.
#[test]
fn the_first_version_6_edit_raises_an_older_scene_and_keeps_its_text() {
    let floor = r#"{"id": "floor", "center": [0, -0.1, 0], "size": [8, 0.2, 8], "color": [90, 90, 90], "solid": true}"#;
    let door = r#"{"id": "door", "center": [0, 1, 0], "size": [2, 2, 0.2], "color": [1, 1, 1], "solid": true}"#;
    let source =
        format!("{{\n  \"version\": 5,\n  \"objects\": [\n    {floor},\n    {door}\n  ]\n}}\n");
    let environment = serde_json::from_str(ENVIRONMENT).expect("an environment");
    let ops = [
        SceneOp::SetEnvironment {
            environment: Some(environment),
        },
        serde_json::from_value(serde_json::json!({
            "op": "set_object", "id": "door",
            "mover": serde_json::from_str::<serde_json::Value>(MOVER).expect("a mover"),
            "light": serde_json::from_str::<serde_json::Value>(LIGHT).expect("a light"),
        }))
        .expect("a set_object operation"),
    ];
    let (after, _) = apply_text(&source, &ops).expect("the version 6 edits apply");
    assert_eq!(after.matches("\"version\": 6").count(), 1, "{after}");
    assert!(after.contains(floor), "the floor keeps its text: {after}");
    let raised = Scene::from_json(&after).expect("the raised scene loads");
    assert!(raised.environment().is_some());
    let door = raised.object("door").expect("the door");
    assert!(door.mover.is_some() && door.light.is_some());

    // Removing the features again leaves version 6, which still reads them.
    let (cleared, _) = apply_text(&after, &[SceneOp::SetEnvironment { environment: None }])
        .expect("the environment clears");
    assert!(cleared.contains("\"version\": 6"));
    assert!(
        Scene::from_json(&cleared)
            .expect("loads")
            .environment()
            .is_none()
    );
}

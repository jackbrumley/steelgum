//! `steelgum_animation_strip` reaches the strip operation through MCP dispatch.

use std::path::Path;

use serde_json::{Map, Value, json};

use super::{ANIMATION_STRIP_TOOL, ProjectContext, call, definitions};

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/steelgum-model/fixtures"
);

fn arguments(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

#[test]
fn the_strip_tool_is_listed_and_dispatched() {
    let listed = definitions()
        .into_iter()
        .find(|tool| tool["name"] == ANIMATION_STRIP_TOOL)
        .expect("the strip tool is listed");
    assert_eq!(listed["annotations"]["readOnlyHint"], true);

    let state = tempfile::tempdir().unwrap();
    let context = ProjectContext::at(Path::new(FIXTURES), state.path());
    // Requests the operation rejects before rendering show the call reached it.
    let bad_times = call(
        ANIMATION_STRIP_TOOL,
        arguments(json!({
            "assets": [{"path": "column.glb"}], "clip": {"file": "plant.clip.json"},
            "times": [], "views": [{"name": "side", "ortho": "left"}],
        })),
        &context,
    )
    .expect("the tool is handled");
    assert!(
        bad_times
            .unwrap_err()
            .to_string()
            .contains("at least one time")
    );
    let unknown_joint = call(
        ANIMATION_STRIP_TOOL,
        arguments(json!({
            "assets": [{"path": "column.glb"}], "clip": {"file": "plant.clip.json"},
            "times": {"count": 2}, "views": [{"name": "side", "ortho": "left"}],
            "overlays": {"contacts": {"joints": ["foot_l"]}},
        })),
        &context,
    )
    .expect("the tool is handled");
    let error = unknown_joint.unwrap_err().to_string();
    assert!(error.contains("foot_l"), "{error}");
}

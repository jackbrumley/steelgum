//! The door game through Steelgum's runner, headless: no window, no GPU.

use std::path::{Path, PathBuf};

use steelgum_bevy::runner::Runner;

use crate::game::DoorGamePlugin;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn runner() -> Runner {
    Runner::new(env!("CARGO_MANIFEST_DIR")).plugin(DoorGamePlugin)
}

#[test]
fn the_door_room_route_passes_in_the_real_game() {
    let report = runner()
        .playtest(&root().join("playtests/door-room.json"), None)
        .expect("the route plays");
    let failed: Vec<_> = report
        .assertions
        .iter()
        .filter(|assertion| !assertion.passed)
        .map(|assertion| &assertion.detail)
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    assert!(report.goal_reached);
    assert_eq!(report.ticks, 135);
    assert_eq!(report.state["goal.reached"], true);
    assert!(
        report.state_problems.is_empty(),
        "{:?}",
        report.state_problems
    );
    let step = report
        .assertions
        .iter()
        .find(|assertion| assertion.state.as_deref() == Some("door.open"))
        .expect("the step's door assertion");
    assert_eq!(step.tick, Some(45));
    assert!(
        report
            .scene_events
            .iter()
            .any(|event| event.kind == "goal-reached" && event.object.as_deref() == Some("goal"))
    );
    let times = report.frame_times.expect("frame times");
    assert_eq!(times.frames, 135);
}

#[test]
fn analog_holds_walk_at_part_speed_in_the_real_game() {
    let report = runner()
        .playtest(&root().join("playtests/door-room-analog.json"), None)
        .expect("the route plays");
    let failed: Vec<_> = report
        .assertions
        .iter()
        .filter(|assertion| !assertion.passed)
        .map(|assertion| &assertion.detail)
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(report.ticks, 90);
}

#[test]
fn a_wrong_expectation_fails_with_what_the_game_published() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let route = folder.path().join("route.json");
    std::fs::write(
        &route,
        r#"{"scene": "examples/door-game/scenes/room.json",
            "steps": [{"ticks": 10}],
            "expect": [{"state": "door.open", "equals": true},
                       {"event": "goal-reached"}]}"#,
    )
    .expect("write the route");
    let report = runner().playtest(&route, None).expect("the route plays");
    assert!(!report.goal_reached);
    let door = &report.assertions[0];
    assert!(!door.passed);
    assert_eq!(door.observed, Some(serde_json::json!(false)));
    assert_eq!(
        door.detail,
        "Expected door.open to equal true. Observed false."
    );
    assert!(!report.assertions[1].passed);
}

#[test]
fn routes_that_do_not_fit_the_game_are_refused_before_it_runs() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let route = folder.path().join("route.json");
    std::fs::write(
        &route,
        r#"{"scene": "examples/door-game/scenes/room.json",
            "steps": [{"ticks": 1, "actions": ["jump"]}],
            "expect": [{"state": "player.speed", "at_least": 1}]}"#,
    )
    .expect("write the route");
    let error = runner().playtest(&route, None).expect_err("refused");
    assert!(error.contains("\"jump\" is not an input action"), "{error}");
    assert!(
        error.contains("\"player.speed\" is not a state key"),
        "{error}"
    );
}

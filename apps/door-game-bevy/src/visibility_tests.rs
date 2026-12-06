//! The door game's capture mode with a visibility report: offscreen, so it
//! needs a GPU but no display. Run with `cargo test -- --ignored visibility`.

use std::ffi::OsString;
use std::path::Path;

use bevy::app::AppExit;
use steelgum::capture::CaptureResults;
use steelgum::capture::visibility::VisibilityState;
use steelgum_bevy::runner::Runner;

use crate::game::DoorGamePlugin;

/// From the start, facing the closed door: the door fills the middle of the
/// view, and the goal pad on the floor beyond it is behind the door and
/// the partitions on either side. `plain` and `reported` show the same
/// view without and with the ID pass, to compare their frame times.
const SHOTS: &str = r#"{"kind": "steelgum.capture-shot-list", "version": 2, "offscreen": true, "shots": [
  {"name": "facing-door", "position": [0, 3.7], "rig": "first_person", "wait_frames": 30,
   "focus": ["door", "goal"]},
  {"name": "plain", "position": [0, 3.7], "rig": "first_person", "wait_frames": 30},
  {"name": "reported", "position": [0, 3.7], "rig": "first_person", "wait_frames": 30,
   "visibility": true}
]}"#;

#[test]
#[ignore = "requires a GPU"]
fn the_door_is_visible_and_the_goal_behind_it_is_hidden() {
    let directory = tempfile::tempdir().expect("a capture folder");
    let shots = directory.path().join("shots.json");
    std::fs::write(&shots, SHOTS).expect("the shot list is written");
    let arguments: Vec<OsString> = vec![
        "door-game".into(),
        "--capture".into(),
        shots.into(),
        "--capture-dir".into(),
        directory.path().into(),
    ];
    let exit = Runner::new(env!("CARGO_MANIFEST_DIR"))
        .plugin(DoorGamePlugin)
        .run_with(arguments);
    assert_eq!(exit, AppExit::Success);
    let results = CaptureResults::read(directory.path()).expect("the capture results");
    let shot = results.screenshot("facing-door").expect("the focus shot");
    let report = shot.visibility.as_ref().expect("a visibility report");
    let printed = serde_json::to_string_pretty(report).expect("the report prints");
    // The real report, for the person running the test.
    println!("{printed}");
    let door = &report.objects["door"];
    assert_eq!(door.state, VisibilityState::Visible, "{printed}");
    assert!(door.screen_box.is_some(), "{printed}");
    let goal = &report.objects["goal"];
    assert_eq!(goal.state, VisibilityState::Hidden, "{printed}");
    assert!(goal.projected_pixels > 0, "{printed}");
    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.starts_with("goal is hidden behind")),
        "{printed}"
    );
    assert!(shot.warnings.is_empty(), "{:?}", shot.warnings);
    let plain = results.screenshot("plain").expect("the plain shot");
    assert!(plain.visibility.is_none());
    for result in &results.screenshots {
        println!(
            "{}: capture frame {:?} ms, frames {:?}",
            result.name, result.capture_frame_ms, result.frame_times
        );
    }
    assert!(Path::new(&directory.path().join("facing-door.png")).is_file());
}

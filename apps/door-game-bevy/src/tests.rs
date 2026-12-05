//! The door game through Steelgum's runner, headless: no window, no GPU.

use std::path::{Path, PathBuf};

use steelgum::playtest::Report;
use steelgum_bevy::runner::Runner;

use crate::game::DoorGamePlugin;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn runner() -> Runner {
    Runner::new(env!("CARGO_MANIFEST_DIR")).plugin(DoorGamePlugin)
}

fn play(route: &str) -> Report {
    let report = runner()
        .playtest(&root().join(route), None, false)
        .expect("the route plays");
    let failed: Vec<_> = report
        .assertions
        .iter()
        .filter(|assertion| !assertion.passed)
        .map(|assertion| &assertion.detail)
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    assert!(
        report.state_problems.is_empty(),
        "{:?}",
        report.state_problems
    );
    report
}

#[test]
fn the_door_room_route_passes_in_the_real_game() {
    let report = play("playtests/door-room.json");
    assert!(report.goal_reached);
    assert_eq!(report.ticks, 135);
    assert_eq!(report.state["goal.reached"], true);
    // The runner drives the camera from the project's profile, from its overview.
    assert_eq!(report.state["camera.rig"], "overview");
    let step = report
        .assertions
        .iter()
        .find(|assertion| assertion.state.as_deref() == Some("logic.movers"))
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

/// The door game's WAV clips are tones Steelgum synthesises, so they carry
/// no third-party licence and can be made again exactly.
#[test]
fn the_sound_bank_loads_and_its_clips_are_engine_tones() {
    let root = root();
    let banks = steelgum::audio::load_banks(&root, steelgum::kinds::NamedFiles::Check)
        .expect("the door game's sound bank");
    let events: Vec<&str> = banks
        .iter()
        .flat_map(|(_, bank)| bank.events.iter().map(|event| event.id.as_str()))
        .collect();
    assert_eq!(
        events,
        [
            "trigger-activated.plate",
            "mover-opened.door",
            "goal.reached"
        ]
    );
    for (name, seconds, frequency) in [
        ("plate-press", 0.12, 660.),
        ("door-open", 0.35, 220.),
        ("goal-reached", 0.5, 880.),
    ] {
        let path = root.join(format!("examples/door-game/sounds/{name}.wav"));
        let bytes = std::fs::read(&path).expect("a checked-in clip");
        assert!(
            bytes == steelgum::audio::wav::tone(8_000, seconds, frequency),
            "{} is not the documented tone",
            path.display()
        );
    }
}

/// A copy of the door game's project whose material library names texture
/// files, and whose sound bank names clips, that the copy does not have, as
/// when a project is copied without assets.
fn project_without_assets() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("temporary folder");
    let copy = |from: &str, to: &str| {
        let target = folder.path().join(to);
        std::fs::create_dir_all(target.parent().expect("a folder")).expect("create the folder");
        std::fs::copy(root().join(from), target).expect("copy into the project");
    };
    copy("steelgum.json", "steelgum.json");
    copy(
        "examples/door-game/scenes/room.json",
        "examples/door-game/scenes/room.json",
    );
    copy("playtests/door-room.json", "playtests/door-room.json");
    copy(
        "examples/door-game/sounds.json",
        "examples/door-game/sounds.json",
    );
    copy(
        "examples/door-game/camera.json",
        "examples/door-game/camera.json",
    );
    copy(
        "examples/door-game/character.json",
        "examples/door-game/character.json",
    );
    copy(
        "schemas/steelgum.surface-materials/example.json",
        "materials.json",
    );
    folder
}

#[test]
fn rules_only_routes_play_in_a_project_copy_without_assets() {
    let project = project_without_assets();
    let route = project.path().join("playtests/door-room.json");
    let report = Runner::new(project.path())
        .plugin(DoorGamePlugin)
        .playtest(&route, None, false)
        .expect("a rules-only route needs no texture or clip files");
    assert!(report.goal_reached, "{:?}", report.assertions);
    assert_eq!(report.ticks, 135);

    let text = std::fs::read_to_string(&route).expect("read the route");
    std::fs::write(&route, text.replacen('{', r#"{"mode": "full","#, 1)).expect("write");
    let error = Runner::new(project.path())
        .plugin(DoorGamePlugin)
        .playtest(&route, None, false)
        .expect_err("a full route loads the textures");
    assert!(error.contains("color.png"), "{error}");
}

#[test]
fn analog_holds_walk_at_part_speed_in_the_real_game() {
    let report = play("playtests/door-room-analog.json");
    assert_eq!(report.ticks, 90);
}

#[test]
fn the_lever_route_opens_the_door_by_interaction() {
    let report = play("playtests/door-lever.json");
    assert!(report.goal_reached);
    let used = report
        .scene_events
        .iter()
        .find(|event| event.kind == "interacted")
        .expect("the lever was used");
    assert_eq!(used.object.as_deref(), Some("lever"));
    assert_eq!(used.label, "Open the door");
    assert_eq!(report.state["logic.movers"]["door"], "closed");
}

#[test]
fn a_wrong_expectation_fails_with_what_the_game_published() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let route = folder.path().join("route.json");
    std::fs::write(
        &route,
        r#"{"scene": "examples/door-game/scenes/room.json",
            "steps": [{"ticks": 10}],
            "expect": [{"state": "logic.movers", "equals": {"door": "open"}},
                       {"event": "goal-reached"}]}"#,
    )
    .expect("write the route");
    let report = runner()
        .playtest(&route, None, false)
        .expect("the route plays");
    assert!(!report.goal_reached);
    let door = &report.assertions[0];
    assert!(!door.passed);
    assert_eq!(door.observed, Some(serde_json::json!({"door": "closed"})));
    assert_eq!(
        door.detail,
        r#"Expected logic.movers to equal {"door":"open"}. Observed {"door":"closed"}."#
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
    let error = runner().playtest(&route, None, false).expect_err("refused");
    assert!(error.contains("\"jump\" is not an input action"), "{error}");
    assert!(
        error.contains("\"player.speed\" is not a state key"),
        "{error}"
    );
}

#[test]
fn a_scene_whose_interactable_names_an_unknown_action_is_refused() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let scene = std::fs::read_to_string(root().join("examples/door-game/scenes/room.json"))
        .expect("read the room")
        .replace(r#""action": "interact""#, r#""action": "pull""#);
    let path = folder.path().join("room.json");
    std::fs::write(&path, scene).expect("write the scene");
    let route = folder.path().join("route.json");
    std::fs::write(
        &route,
        r#"{"steps": [{"ticks": 1}], "expect": [{"state": "goal.reached", "equals": false}]}"#,
    )
    .expect("write the route");
    let error = match runner().playtest(&route, Some(&path), false) {
        Ok(_) => panic!("the scene was accepted"),
        Err(error) => error,
    };
    assert!(error.contains("/objects/9/interactable/action"), "{error}");
}

#[test]
fn a_playtest_exits_with_whether_the_route_passed_or_could_not_run() {
    use bevy::app::AppExit;
    use steelgum::check_exit::CheckExit;

    let folder = tempfile::tempdir().expect("temporary folder");
    let failing = folder.path().join("failing.json");
    std::fs::write(
        &failing,
        r#"{"scene": "examples/door-game/scenes/room.json",
            "steps": [{"ticks": 10}],
            "expect": [{"state": "logic.movers", "equals": {"door": "open"}}]}"#,
    )
    .expect("write the route");
    let missing = folder.path().join("missing.json");
    let exit =
        |route: &Path| runner().run_with(["door-game".into(), "--playtest".into(), route.into()]);
    let code = |outcome: CheckExit| AppExit::from_code(outcome.code());
    assert_eq!(
        exit(&root().join("playtests/door-lever.json")),
        code(CheckExit::Passed)
    );
    assert_eq!(exit(&failing), code(CheckExit::Failed));
    assert_eq!(exit(&missing), code(CheckExit::CouldNotRun));
    assert_ne!(code(CheckExit::Failed), code(CheckExit::CouldNotRun));
}

#[test]
fn the_runner_moves_the_player_by_its_character_profile() {
    let report = play("playtests/door-character.json");
    assert!(report.goal_reached);
    assert_eq!(report.state["character.motion"], "grounded");
    // Walking recovers, so the pool stays full.
    assert_eq!(report.state["character.stamina"], 100.);
}

#[test]
fn the_profile_limits_locks_drains_and_suspends_the_player() {
    let report = play("playtests/door-character-rules.json");
    assert_eq!(report.state["character.tier"], "sprint");
    assert_eq!(report.state["character.motion"], "grounded");
    assert_eq!(report.state["character.draining"], serde_json::json!([]));
}

#[test]
fn free_look_turns_the_head_and_an_input_hold_stills_the_player() {
    let report = play("playtests/door-character-look.json");
    assert!(report.goal_reached, "{:?}", report.assertions);
    assert_eq!(report.ticks, 92);
    assert_eq!(report.state["character.input-holds"], serde_json::json!([]));
}

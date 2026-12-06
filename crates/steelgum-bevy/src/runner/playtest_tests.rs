//! A test game that records what a route's steps deliver: analog axes, view
//! turns and game commands, played headless through the real runner.

use std::path::Path;

use bevy::prelude::*;
use serde_json::json;
use steelgum::declaration::{CommandKey, StateKey};
use steelgum::input::{ActionId, InputConfig};
use steelgum::playtest::scripted::PlaytestMode;

use crate::input::InputActions;
use crate::runner::{
    FixedTick, GameCommand, GamePlugin, GameSetup, GameState, Runner, RunnerApp, Session,
};

const AXES: StateKey<[f32; 2]> = StateKey::new("probe.axes", "Strafe and forward axes.");
const LOOK: StateKey<[f32; 2]> = StateKey::new("probe.look", "The view turn so far, in degrees.");
const EQUIPPED: StateKey<Vec<String>> = StateKey::new("probe.equipped", "Items, in order.");
const EQUIPPED_AT: StateKey<Vec<u32>> = StateKey::new("probe.equipped-at", "Ticks of each item.");
const EQUIP: CommandKey<String> = CommandKey::new("equip", "Equip the named item.");

const INPUT: &str = r#"{
  "contexts": [{"id": "play", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Play"}],
  "actions": [
    {"id": "move-forward", "uuid": "01900000-0000-7000-8000-000000000102", "label": "Forward", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyW"], "mode": "hold"},
    {"id": "move-back", "uuid": "01900000-0000-7000-8000-000000000103", "label": "Back", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyS"], "mode": "hold"},
    {"id": "move-left", "uuid": "01900000-0000-7000-8000-000000000104", "label": "Left", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyA"], "mode": "hold"},
    {"id": "move-right", "uuid": "01900000-0000-7000-8000-000000000105", "label": "Right", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyD"], "mode": "hold"},
    {"id": "interact", "uuid": "03eb2e7d-6f2b-5138-acc1-e60f1cfae76b", "label": "Interact", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyE"], "mode": "hold"}
  ]
}"#;

struct ProbeGame;

#[derive(Default, Resource)]
struct Probe {
    axes: [f32; 2],
    look: [f32; 2],
    equipped: Vec<String>,
    equipped_at: Vec<u32>,
}

#[derive(Resource)]
struct Actions {
    forward: ActionId,
    back: ActionId,
    left: ActionId,
    right: ActionId,
}

impl GamePlugin for ProbeGame {
    fn setup(&self, game: &mut GameSetup) -> Result<(), String> {
        let input: InputConfig = serde_json::from_str(INPUT).map_err(|error| error.to_string())?;
        game.default_input(input);
        game.declare()
            .state(AXES)
            .state(LOOK)
            .state(EQUIPPED)
            .state(EQUIPPED_AT)
            .command(EQUIP);
        Ok(())
    }

    fn build(&self, app: &mut App, _session: &Session) -> Result<(), String> {
        let map = app
            .world()
            .get_resource::<InputActions>()
            .ok_or("the probe game needs input actions")?
            .map();
        let find = |id: &str| map.action(id).map_err(|error| error.to_string());
        let actions = Actions {
            forward: find("move-forward")?,
            back: find("move-back")?,
            left: find("move-left")?,
            right: find("move-right")?,
        };
        app.insert_resource(actions)
            .init_resource::<Probe>()
            .add_systems(FixedUpdate, record)
            .publish_state(publish);
        Ok(())
    }
}

fn record(
    input: Res<InputActions>,
    actions: Res<Actions>,
    tick: Res<FixedTick>,
    mut commands: MessageReader<GameCommand>,
    mut probe: ResMut<Probe>,
) {
    probe.axes = [
        input.axis(actions.left, actions.right),
        input.axis(actions.back, actions.forward),
    ];
    let [yaw, pitch] = input.look_degrees();
    probe.look[0] += yaw;
    probe.look[1] += pitch;
    for command in commands.read() {
        if let Some(item) = command.read(EQUIP) {
            probe.equipped.push(item.expect("the declared type reads"));
            probe.equipped_at.push(tick.0);
        }
    }
}

fn publish(probe: Res<Probe>, mut state: ResMut<GameState>) {
    state.set(AXES, &probe.axes);
    state.set(LOOK, &probe.look);
    state.set(EQUIPPED, &probe.equipped);
    state.set(EQUIPPED_AT, &probe.equipped_at);
}

fn play(route: &serde_json::Value) -> Result<steelgum::playtest::Report, String> {
    play_tracing(route, false)
}

fn play_tracing(
    route: &serde_json::Value,
    trace_state: bool,
) -> Result<steelgum::playtest::Report, String> {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("route.json");
    let mut route = route.clone();
    route["kind"] = json!("steelgum.playtest-route");
    route["version"] = json!(2);
    std::fs::write(&path, route.to_string()).expect("write the route");
    Runner::new(env!("CARGO_MANIFEST_DIR"))
        .plugin(ProbeGame)
        .playtest(Path::new(&path), None, trace_state)
}

/// The UUID of the door game's room, `examples/door-game/scenes/room.json`.
const SCENE: &str = "7790b13a-c637-5c5c-a59b-ac7bd38ca7a2";

#[test]
fn steps_deliver_analog_holds_turns_and_commands() {
    let report = play(&json!({
        "scene": SCENE,
        "steps": [
            {"ticks": 4,
             "analog": {"move-forward": 0.25, "move-left": 0.5},
             "turn_degrees": [90, -20],
             "commands": [{"command": "equip", "arguments": "rifle"}],
             "expect": [{"state": "probe.axes", "near": [-0.5, 0.25], "within": 1e-6},
                        {"state": "probe.look", "near": [90, -20], "within": 1e-3},
                        {"state": "probe.equipped", "equals": ["rifle"]}]},
            {"ticks": 2, "actions": ["move-right"],
             "commands": [{"command": "equip", "arguments": "pistol"}]}
        ],
        "expect": [{"state": "probe.axes", "equals": [1, 0]},
                   {"state": "probe.look", "near": [90, -20], "within": 1e-3},
                   {"state": "probe.equipped", "equals": ["rifle", "pistol"]}]
    }))
    .expect("the route plays");
    let failed: Vec<_> = report
        .assertions
        .iter()
        .filter(|assertion| !assertion.passed)
        .map(|assertion| &assertion.detail)
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
    // Each step's commands arrive once, on its first tick.
    let at = report.state["probe.equipped-at"]
        .as_array()
        .expect("ticks")
        .iter()
        .map(|tick| tick.as_u64().expect("a tick"))
        .collect::<Vec<_>>();
    assert_eq!(at.len(), 2, "{at:?}");
    assert_eq!(at[1] - at[0], 4, "{at:?}");
}

#[test]
fn routes_with_undeclared_commands_or_bad_arguments_are_refused() {
    let error = play(&json!({
        "scene": SCENE,
        "steps": [{"ticks": 1, "analog": {"jump": 0.5},
                   "commands": [{"command": "reload", "arguments": null},
                                {"command": "equip", "arguments": 3}]}],
        "expect": [{"state": "probe.equipped", "equals": []}]
    }))
    .expect_err("refused before the game runs");
    assert!(
        error.contains("/steps/0/analog/jump: \"jump\" is not an input action"),
        "{error}"
    );
    assert!(
        error.contains("/steps/0/commands/0/command: \"reload\" is not a command"),
        "{error}"
    );
    assert!(error.contains("/steps/0/commands/1/arguments: "), "{error}");
}

#[test]
fn the_state_timeline_names_changes_steps_and_ignored_input() {
    let report = play_tracing(
        &json!({
            "scene": SCENE,
            "steps": [
                {"ticks": 2, "actions": ["move-right"]},
                {"ticks": 3, "actions": ["move-right", "interact"]}
            ],
            "expect": [{"state": "probe.axes", "equals": [1, 0]}]
        }),
        true,
    )
    .expect("the route plays");
    assert_eq!(report.mode, Some(PlaytestMode::Rules));
    let timeline = report.timeline.expect("a timeline");
    assert_eq!(timeline[0].changed["probe.axes"], json!([0., 0.]));
    let moving = timeline
        .iter()
        .find(|entry| entry.step.as_ref().is_some_and(|step| step.index == 0))
        .expect("the first step");
    assert_eq!(moving.step.as_ref().expect("step").actions, ["move-right"]);
    assert_eq!(moving.changed["probe.axes"], json!([1., 0.]));
    let ignored = timeline.last().expect("the last entry");
    assert_eq!(ignored.tick, report.ticks, "{timeline:#?}");
    assert!(
        ignored
            .note
            .as_deref()
            .is_some_and(|note| note.contains("3 ticks changed no declared state")),
        "{timeline:#?}"
    );
}

#[test]
fn a_route_asks_for_full_mode_and_a_timeline_itself() {
    let full = play(&json!({
        "scene": SCENE, "mode": "full", "trace_state": true,
        "steps": [{"ticks": 1}],
        "expect": [{"state": "probe.equipped", "equals": []}]
    }))
    .expect("the route plays");
    assert_eq!(full.mode, Some(PlaytestMode::Full));
    assert!(full.timeline.is_some());
    let untraced = play(&json!({
        "scene": SCENE, "steps": [{"ticks": 1}],
        "expect": [{"state": "probe.equipped", "equals": []}]
    }))
    .expect("the route plays");
    assert!(untraced.timeline.is_none());
}

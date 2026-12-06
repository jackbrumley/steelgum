//! A test game that carries the door room's lever and plate to the player
//! and marks the door as placed too, played headless through the real runner.

use std::path::Path;

use bevy::prelude::*;
use serde_json::json;
use steelgum::input::InputConfig;

use super::GamePlaced;
use crate::runner::{GamePlugin, GameSetup, Runner, Session, Subject};
use crate::scene::{authored_rotation, rotation_degrees};

const INPUT: &str = r#"{
  "contexts": [{"id": "play", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Play"}],
  "actions": [{"id": "interact", "uuid": "03eb2e7d-6f2b-5138-acc1-e60f1cfae76b", "label": "Interact", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyE"], "mode": "hold"}]
}"#;

struct CarryGame;

impl GamePlugin for CarryGame {
    fn setup(&self, game: &mut GameSetup) -> Result<(), String> {
        let input: InputConfig = serde_json::from_str(INPUT).map_err(|error| error.to_string())?;
        game.default_input(input);
        Ok(())
    }

    fn build(&self, app: &mut App, _session: &Session) -> Result<(), String> {
        app.add_systems(Startup, spawn);
        Ok(())
    }
}

fn spawn(mut commands: Commands) {
    // The player stands at the room's start, looking north (-Z).
    commands.spawn((
        Subject {
            half_extents: Vec3::splat(0.3),
        },
        Transform::from_xyz(0., 0.3, 3.7),
    ));
    let placed = |object: &str| GamePlaced {
        object: object.to_owned(),
    };
    // Authored at [1.3, 0.6, 0.3], out of reach; the game carries it ahead.
    commands.spawn((placed("lever"), Transform::from_xyz(0., 0.6, 3.)));
    // Authored at the doorway; the game slides it under the player.
    commands.spawn((placed("plate"), Transform::from_xyz(0., 0.035, 3.7)));
    // The door has a mover, so placing it is refused and it keeps to scene logic.
    commands.spawn((placed("door"), Transform::from_xyz(5., 5., 5.)));
}

#[test]
fn interactions_and_triggers_follow_objects_the_game_moves() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("route.json");
    let route = json!({
        "kind": "steelgum.playtest-route",
        "version": 2,
        "scene": "7790b13a-c637-5c5c-a59b-ac7bd38ca7a2",
        "steps": [{"ticks": 2, "expect": [
            {"state": "interaction.available",
             "equals": {"object": "lever", "action": "03eb2e7d-6f2b-5138-acc1-e60f1cfae76b", "prompt": "Open the door"}},
            {"state": "logic.triggers", "equals": ["plate"]},
            {"state": "logic.movers", "equals": {"door": "opening"}}
        ]}]
    });
    std::fs::write(&path, route.to_string()).expect("write the route");
    let report = Runner::new(env!("CARGO_MANIFEST_DIR"))
        .plugin(CarryGame)
        .playtest(Path::new(&path), None, false)
        .expect("the route plays");
    let failed: Vec<_> = report
        .assertions
        .iter()
        .filter(|assertion| !assertion.passed)
        .map(|assertion| &assertion.detail)
        .collect();
    assert!(failed.is_empty(), "{failed:?}");
}

#[test]
fn a_transform_rotation_reads_back_in_the_scene_format() {
    let authored = [10., 90., -20.];
    let read = rotation_degrees(authored_rotation(Some(authored)));
    for (read, authored) in read.into_iter().zip(authored) {
        assert!((read - authored).abs() < 1e-3, "{read:?} {authored:?}");
    }
}

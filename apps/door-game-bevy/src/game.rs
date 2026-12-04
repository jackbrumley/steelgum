//! The door game plugged into Steelgum's runner: its rules from the
//! `door-game` package, drawn from the authored scene, driven by input
//! actions, with its state published for captures, playtests and the HUD.
//!
//! The plate, the door and the lever are scene data that the runner's scene
//! logic runs: the game marks its player as the logic's `Subject` and
//! collides with the scene where the logic has moved it. The camera is the
//! project's camera profile, an overview of the room and a first-person
//! view, which the runner drives from the player marked `CameraSubject`.

use std::sync::Arc;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use door_game::{DEMO_SCENE, DoorGame, GOAL_ID, PLAYER_ID, STEP};
use steelgum::Scene;
use steelgum::declaration::StateKey;
use steelgum::input::ActionId;
use steelgum_bevy::audio::{PlaySound, SoundId};
use steelgum_bevy::input::InputActions;
use steelgum_bevy::runner::{
    CameraRegion, CameraSubject, GameEvents, GamePlugin, GameSetup, GameState, RunMode, RunOptions,
    RunnerApp, SceneLogic, Session, ShotStage, Subject,
};
use steelgum_bevy::scene::{DisplayedScene, SceneAssets, SurfaceMaterials, scene_mesh};

use crate::updates;
use steelgum::error_chain::ErrorChain;

const TITLE: &str = "Steelgum | Door Game";
const UPDATE_FAILED: &str = "--update-failed";

const PLAYER_POSITION: StateKey<[f32; 3]> = StateKey::new(
    "player.position",
    "The player's centre in world space, in metres.",
);
const GOAL_REACHED: StateKey<bool> =
    StateKey::new("goal.reached", "The player has reached the goal.");

/// Played when the player reaches the goal, as the project's sound bank
/// defines it. The plate and door sound through their scene events
/// (`trigger-activated.plate`, `mover-opened.door`), with no game code.
const GOAL_SOUND: SoundId = SoundId::new("goal.reached");

pub struct DoorGamePlugin;

#[derive(Resource)]
struct Game(DoorGame);

/// The input actions the door game reads, resolved once.
#[derive(Resource)]
struct Actions {
    forward: ActionId,
    back: ActionId,
    left: ActionId,
    right: ActionId,
    restart: ActionId,
    quit: ActionId,
}

#[derive(Component)]
struct PlayerMesh;

impl GamePlugin for DoorGamePlugin {
    fn setup(&self, game: &mut GameSetup) -> Result<(), String> {
        let input = door_game::input().map_err(|error| ErrorChain(&error).to_string())?;
        game.version("steelgum", env!("CARGO_PKG_VERSION"))
            .title(TITLE)
            .window_size(1100, 760)
            .fixed_step(STEP)
            .default_input(input)
            .default_camera(include_str!("../../../examples/door-game/camera.json"))
            .command(
                "--check-updates",
                None,
                "Print the installed version and the latest release as JSON.",
                |_, _| check_for_updates(),
            )
            .option(
                UPDATE_FAILED,
                None,
                "Reserved for the updater's relaunch after a failed install.",
            );
        game.declare()
            .state(PLAYER_POSITION)
            .state(GOAL_REACHED)
            .sound(GOAL_SOUND.as_str());
        Ok(())
    }

    fn build(&self, app: &mut App, session: &Session) -> Result<(), String> {
        let game = match session.scene() {
            Some(scene) => {
                let text = std::fs::read_to_string(&scene.file).map_err(|error| {
                    format!(
                        "Could not read {}: {}",
                        scene.file.display(),
                        ErrorChain(&error)
                    )
                })?;
                if let Some(path) = &scene.project_path {
                    let drawn =
                        Scene::from_json(&text).map_err(|error| ErrorChain(&error).to_string())?;
                    app.insert_resource(DisplayedScene::new(path.clone(), Arc::new(drawn)));
                }
                DoorGame::load_scene(&scene.file)
            }
            None => {
                // Outside a project the runner has no scene, so the game
                // gives its scene logic the scene it ships.
                let scene =
                    Scene::from_json(DEMO_SCENE).map_err(|error| ErrorChain(&error).to_string())?;
                app.insert_resource(SceneLogic::new(Arc::new(scene), None)?);
                DoorGame::demo_scene()
            }
        }
        .map_err(|error| ErrorChain(&error).to_string())?;
        let actions = Actions::resolve(app)?;
        app.insert_resource(Game(game))
            .insert_resource(actions)
            .add_systems(Startup, setup_scene)
            .add_systems(FixedUpdate, (step_game, report_goal).chain())
            .add_systems(Update, (handle_controls, show_guidance).chain())
            .stage_shots(place_player)
            .publish_state(publish);
        if session.mode() == RunMode::Play && !is_bundled_player() {
            let failed = app.world().resource::<RunOptions>().is_set(UPDATE_FAILED);
            app.insert_non_send(updates::Updates::new(failed))
                .add_systems(Startup, updates::startup)
                .add_systems(Update, updates::poll);
        }
        Ok(())
    }
}

impl Actions {
    fn resolve(app: &App) -> Result<Self, String> {
        let actions = app
            .world()
            .get_resource::<InputActions>()
            .ok_or("The door game needs input actions")?;
        let map = actions.map();
        let find = |id: &str| {
            map.action(id)
                .map_err(|error| format!("Input action {id:?}: {}", ErrorChain(&error)))
        };
        Ok(Self {
            forward: find("move-forward")?,
            back: find("move-back")?,
            left: find("move-left")?,
            right: find("move-right")?,
            restart: find("restart")?,
            quit: find("quit")?,
        })
    }
}

fn check_for_updates() -> Result<(), String> {
    let check = steelgum_update::check_for_updates(env!("CARGO_PKG_VERSION"))
        .map_err(|error| ErrorChain(&error).to_string())?;
    let json = serde_json::to_string_pretty(&check)
        .map_err(|error| format!("could not format update status: {}", ErrorChain(&error)))?;
    println!("{json}");
    Ok(())
}

pub(crate) fn is_bundled_player() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        exe.file_stem()
            .is_some_and(|name| name.eq_ignore_ascii_case("steelgum-player"))
    })
}

fn setup_scene(
    mut commands: Commands,
    game: Res<Game>,
    surfaces: Res<SurfaceMaterials>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let mut assets = SceneAssets {
        cube: meshes.add(Cuboid::new(1., 1., 1.)),
        meshes: &mut meshes,
        materials: &mut materials,
        surfaces: &surfaces,
    };
    for object in game.0.scene().objects() {
        let mut entity = commands.spawn(scene_mesh(object, &mut assets, false));
        if object.id == PLAYER_ID {
            let [x, y, z] = game.0.subject().half_extents;
            entity.insert((
                PlayerMesh,
                Subject {
                    half_extents: Vec3::new(x, y, z),
                },
                // The eye sits on top of the player's box, and a
                // first-person view hides the box it looks out of.
                CameraSubject { eye_height: y },
                CameraRegion("body".to_owned()),
            ));
        }
    }
}

/// One fixed step of the door game's rules, moving in world X and Z. The
/// player's transform moves in the same tick, so the scene logic that runs
/// after it sees where the player is now.
fn step_game(
    input: Res<InputActions>,
    actions: Res<Actions>,
    logic: Res<SceneLogic>,
    mut game: ResMut<Game>,
    mut players: Query<&mut Transform, With<PlayerMesh>>,
) {
    game.0.step(
        [
            input.axis(actions.left, actions.right),
            input.axis(actions.forward, actions.back),
        ],
        logic.logic(),
    );
    for mut transform in &mut players {
        transform.translation = Vec3::from_array(game.0.status().player);
    }
}

/// Report reaching the goal as a scene event for the editor's timeline and
/// playtest expectations, and sound it.
fn report_goal(
    game: Res<Game>,
    session: Res<Session>,
    mut events: ResMut<GameEvents>,
    mut sounds: MessageWriter<PlaySound>,
    mut reported: Local<bool>,
) {
    let won = game.0.status().won;
    if won && !*reported {
        sounds.write(PlaySound::global(GOAL_SOUND));
    }
    let Some(scene) = session
        .scene()
        .and_then(|scene| scene.project_path.as_deref())
    else {
        // A scene outside the project has no project path for the timeline.
        *reported = won;
        return;
    };
    if won && !*reported {
        let position = game.0.scene().object(GOAL_ID).map(|goal| goal.center);
        if let Err(message) = events.scene_event(
            scene,
            "goal-reached",
            "Goal reached",
            Some(GOAL_ID),
            position,
        ) {
            steelgum::log::error(format_args!("Door game: {message}"));
        }
    }
    *reported = won;
}

fn place_player(
    stage: Res<ShotStage>,
    mut game: ResMut<Game>,
    mut players: Query<&mut Transform, With<PlayerMesh>>,
) {
    if stage.placing() {
        game.0.place_player(stage.shot.position);
        let [yaw, pitch] = stage.view_degrees();
        for mut transform in &mut players {
            transform.translation = Vec3::from_array(game.0.status().player);
            transform.rotation = steelgum::camera::view_rotation(yaw, pitch);
        }
    }
}

fn publish(game: Res<Game>, mut state: ResMut<GameState>) {
    let status = game.0.status();
    state.set(PLAYER_POSITION, &status.player);
    state.set(GOAL_REACHED, &status.won);
}

fn handle_controls(
    input: Res<InputActions>,
    actions: Res<Actions>,
    session: Res<Session>,
    mut game: ResMut<Game>,
    mut logic: ResMut<SceneLogic>,
    mut exit: MessageWriter<AppExit>,
) {
    if input.just_pressed(actions.restart) {
        game.0.restart();
        logic.restart();
    }
    if session.mode() == RunMode::Play && input.just_pressed(actions.quit) {
        exit.write(AppExit::Success);
    }
}

fn show_guidance(
    game: Res<Game>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    updates: Option<NonSend<updates::Updates>>,
) {
    let Ok(mut window) = window.single_mut() else {
        return;
    };
    let guidance = if game.0.status().won {
        "Goal reached! Press R to restart"
    } else {
        "WASD or arrows to move. Step on the plate or use the lever"
    };
    let mut title = format!("{TITLE} | {guidance}");
    if let Some(updates) = updates.as_ref() {
        title.push_str(" | ");
        title.push_str(updates.window_status());
    }
    if window.title != title {
        window.title = title;
    }
}

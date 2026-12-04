//! The door game plugged into Steelgum's runner: its rules from the
//! `door-game` package, drawn from the authored scene, driven by input
//! actions, with its state published for captures, playtests and the HUD.

use std::sync::Arc;

use bevy::app::AppExit;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use door_game::{DOOR_ID, DoorGame, GOAL_ID, PLATE_ID, PLAYER_ID, STEP, Status};
use steelgum::Scene;
use steelgum::declaration::StateKey;
use steelgum::input::ActionId;
use steelgum_bevy::input::InputActions;
use steelgum_bevy::runner::{
    GameEvents, GamePlugin, GameSetup, GameState, RunMode, RunOptions, RunnerApp, Session,
    ShotStage,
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
const PLATE_PRESSED: StateKey<bool> =
    StateKey::new("plate.pressed", "The player stands on the pressure plate.");
const DOOR_OPEN: StateKey<bool> = StateKey::new("door.open", "The door is up and can be passed.");
const DOOR_HOLD_MS: StateKey<u32> = StateKey::new(
    "door.hold-ms",
    "Milliseconds the door stays open after the player leaves the plate.",
);
const GOAL_REACHED: StateKey<bool> =
    StateKey::new("goal.reached", "The player has reached the goal.");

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

#[derive(Component)]
struct DoorMesh {
    closed_center: Vec3,
    height: f32,
}

impl GamePlugin for DoorGamePlugin {
    fn setup(&self, game: &mut GameSetup) -> Result<(), String> {
        let input = door_game::input().map_err(|error| ErrorChain(&error).to_string())?;
        game.version("steelgum", env!("CARGO_PKG_VERSION"))
            .title(TITLE)
            .window_size(1100, 760)
            .fixed_step(STEP)
            .default_input(input)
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
            .state(PLATE_PRESSED)
            .state(DOOR_OPEN)
            .state(DOOR_HOLD_MS)
            .state(GOAL_REACHED);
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
            None => DoorGame::demo_scene(),
        }
        .map_err(|error| ErrorChain(&error).to_string())?;
        let actions = Actions::resolve(app)?;
        app.insert_resource(Game(game))
            .insert_resource(actions)
            .insert_resource(ClearColor(Color::srgb_u8(17, 23, 32)))
            .add_systems(Startup, setup_scene)
            .add_systems(FixedUpdate, (step_game, report_events).chain())
            .add_systems(Update, (handle_controls, sync_scene).chain())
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
        match object.id.as_str() {
            PLAYER_ID => {
                entity.insert(PlayerMesh);
            }
            DOOR_ID => {
                entity.insert(DoorMesh {
                    closed_center: Vec3::from_array(object.center),
                    height: object.size[1],
                });
            }
            _ => {}
        }
    }
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 12.5, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 6000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(-4.0, 8.0, 5.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}

/// One fixed step of the door game's rules, moving in world X and Z.
fn step_game(input: Res<InputActions>, actions: Res<Actions>, mut game: ResMut<Game>) {
    game.0.step([
        input.axis(actions.left, actions.right),
        input.axis(actions.forward, actions.back),
    ]);
}

/// Report the plate, door and goal as scene events for the editor's
/// timeline and playtest expectations.
fn report_events(
    game: Res<Game>,
    session: Res<Session>,
    mut events: ResMut<GameEvents>,
    mut previous: Local<Status>,
) {
    let status = game.0.status();
    let Some(scene) = session
        .scene()
        .and_then(|scene| scene.project_path.as_deref())
    else {
        // A scene outside the project has no project path for the timeline.
        *previous = status;
        return;
    };
    let objects = game.0.scene();
    let changes = [
        (
            status.plate_pressed && !previous.plate_pressed,
            "trigger-activated",
            "Plate pressed",
            PLATE_ID,
        ),
        (
            status.door_open && !previous.door_open,
            "door-opened",
            "Door opened",
            DOOR_ID,
        ),
        (
            status.won && !previous.won,
            "goal-reached",
            "Goal reached",
            GOAL_ID,
        ),
    ];
    for (_, kind, label, id) in changes.into_iter().filter(|(happened, ..)| *happened) {
        let position = objects.object(id).map(|object| object.center);
        if let Err(error) = events.scene_event(scene, kind, label, Some(id), position) {
            steelgum::log::error(format_args!("Door game: {error}"));
        }
    }
    *previous = status;
}

fn place_player(stage: Res<ShotStage>, mut game: ResMut<Game>) {
    if stage.placing() {
        game.0.place_player(stage.shot.position);
    }
}

fn publish(game: Res<Game>, mut state: ResMut<GameState>) {
    let status = game.0.status();
    state.set(PLAYER_POSITION, &status.player);
    state.set(PLATE_PRESSED, &status.plate_pressed);
    state.set(DOOR_OPEN, &status.door_open);
    state.set(DOOR_HOLD_MS, &status.door_hold_ms);
    state.set(GOAL_REACHED, &status.won);
}

fn handle_controls(
    input: Res<InputActions>,
    actions: Res<Actions>,
    session: Res<Session>,
    mut game: ResMut<Game>,
    mut exit: MessageWriter<AppExit>,
) {
    if input.just_pressed(actions.restart) {
        game.0.restart();
    }
    if session.mode() == RunMode::Play && input.just_pressed(actions.quit) {
        exit.write(AppExit::Success);
    }
}

fn sync_scene(
    game: Res<Game>,
    mut players: Query<&mut Transform, (With<PlayerMesh>, Without<DoorMesh>)>,
    mut doors: Query<(&DoorMesh, &mut Transform)>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
    updates: Option<NonSend<updates::Updates>>,
) {
    let status = game.0.status();
    for mut transform in &mut players {
        transform.translation = Vec3::from_array(status.player);
    }
    for (door, mut transform) in &mut doors {
        transform.translation = door.closed_center;
        if status.door_open {
            transform.translation.y += door.height;
        }
    }
    if let Ok(mut window) = window.single_mut() {
        let guidance = if status.won {
            "Goal reached! Press R to restart"
        } else if status.plate_pressed {
            "Plate pressed. Go through the open door"
        } else if status.door_open {
            "Door open. Reach the goal"
        } else {
            "WASD or arrows to move. Step on the plate"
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
}

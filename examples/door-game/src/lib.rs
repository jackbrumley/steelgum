//! A small game using Steelgum's scene format and coordinates.
//!
//! The scene's data does the rest: the plate is an `activate` trigger and
//! the door a `mover`, run by `steelgum::logic`, and the lever beside the
//! door is an interactable that opens it too. The player walks by the
//! character profile in `character.json`, through Steelgum's character
//! motor. The game owns only the goal.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use serde::Serialize;
use steelgum::character::{CharacterMotor, CharacterProfile, Intent};
use steelgum::input::InputConfig;
use steelgum::logic::{Logic, LogicError};
use steelgum::subject::Subject;
use steelgum::{CollisionLayer, Scene, SceneError};
use steelgum_physics::{CharacterQueries, ColliderFilter, MoveError, SceneColliders};
use thiserror::Error;

pub const STEP: Duration = Duration::from_millis(20);
pub const PLAYER_ID: &str = "player";
pub const GOAL_ID: &str = "goal";
/// The `data_documents` ID of the player's character profile.
pub const CHARACTER_PROFILE_ID: &str = "door-player";
/// The scene the game plays when it runs outside a project.
pub const DEMO_SCENE: &str = include_str!("../../../scenes/room.json");

const DEMO_STEPS: usize = 200;

#[derive(Debug, Error)]
pub enum GameError {
    #[error(transparent)]
    Scene(#[from] SceneError),
    #[error(transparent)]
    Logic(#[from] LogicError),
    #[error("could not read scene {path}")]
    ReadScene { path: PathBuf, source: io::Error },
    #[error("invalid scene {path}")]
    InvalidScene { path: PathBuf, source: SceneError },
    #[error("the door game scene is missing object {0:?}")]
    MissingObject(&'static str),
    #[error("the scripted playthrough did not reach the goal")]
    GoalNotReached,
    #[error("the door game's project manifest is invalid")]
    Manifest(#[source] steelgum::project::ProjectError),
    #[error("the door game's project manifest declares no input actions")]
    NoInput,
    #[error("the door game's character profile is invalid: {0}")]
    Profile(String),
    #[error("the door's collider could not follow the scene logic")]
    Collision(#[source] MoveError),
}

/// The door game's project manifest: the repository's own `steelgum.json`.
const MANIFEST: &str = include_str!("../../../steelgum.json");

/// The door game's input actions from its project manifest, for projects
/// that declare none, such as starter projects that play the bundled door
/// game.
pub fn input() -> Result<InputConfig, GameError> {
    let path = Path::new(steelgum::project::MANIFEST_FILE);
    steelgum::project::ProjectManifest::parse(path, MANIFEST.as_bytes())
        .map_err(GameError::Manifest)?
        .input
        .ok_or(GameError::NoInput)
}

/// The player's character profile, for projects that list none.
pub fn character_profile() -> Result<CharacterProfile, GameError> {
    steelgum::character::parse_profile(
        include_str!("../character.json"),
        Path::new("examples/door-game/character.json"),
    )
    .map_err(GameError::Profile)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    pub player: [f32; 3],
    pub won: bool,
}

pub struct DoorGame {
    scene: Scene,
    start: [f32; 3],
    goal_index: usize,
    status: Status,
}

impl DoorGame {
    pub fn new(scene: Scene) -> Result<Self, GameError> {
        let find = |id| {
            scene
                .objects()
                .iter()
                .position(|object| object.id == id)
                .ok_or(GameError::MissingObject(id))
        };
        let goal_index = find(GOAL_ID)?;
        let start = scene.objects()[find(PLAYER_ID)?].center;
        let mut game = Self {
            scene,
            start,
            goal_index,
            status: Status::default(),
        };
        game.restart();
        Ok(game)
    }

    pub fn demo_scene() -> Result<Self, GameError> {
        Self::new(Scene::from_json(DEMO_SCENE)?)
    }

    pub fn load_scene(path: impl AsRef<Path>) -> Result<Self, GameError> {
        let path = path.as_ref();
        let text = fs::read_to_string(path).map_err(|source| GameError::ReadScene {
            path: path.to_owned(),
            source,
        })?;
        let scene = Scene::from_json(&text).map_err(|source| GameError::InvalidScene {
            path: path.to_owned(),
            source,
        })?;
        Self::new(scene)
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn restart(&mut self) {
        self.status = Status {
            player: self.start,
            won: false,
        };
        self.update_goal();
    }

    /// The player's centre is now here, as the character motor moved it.
    pub fn observe(&mut self, player: [f32; 3]) {
        self.status.player = player;
        self.update_goal();
    }

    /// Walk ahead until the plate opens the door and the goal is reached,
    /// moving the player with the character motor and stepping the scene
    /// logic as the runner does.
    pub fn run_demo(&mut self) -> Result<(), GameError> {
        self.restart();
        let profile = character_profile()?;
        let mut logic = Logic::new(&self.scene)?;
        let mut colliders = SceneColliders::new(&self.scene);
        let [x, y, z] = self.start;
        let mut motor = CharacterMotor::new(&profile, [x, y, z], 0.);
        let feet_below_centre = motor.shape(&profile).height() / 2.;
        motor.place([x, y - feet_below_centre, z], 0., 0.);
        let forward = Intent {
            movement: [0., 1.],
            look_scale: 1.,
            ..Intent::default()
        };
        let seconds = STEP.as_secs_f32();
        for _ in 0..DEMO_STEPS {
            colliders.follow(&logic).map_err(GameError::Collision)?;
            let world = CharacterQueries {
                colliders: &colliders,
                layer: CollisionLayer::Movement,
                filter: ColliderFilter::All,
            };
            motor.step(&profile, &forward, &world, seconds);
            self.observe(motor.body(&profile).center());
            logic.step(seconds, Some(&player_subject(&profile, &motor)), &[]);
            if self.status.won {
                return Ok(());
            }
        }
        Err(GameError::GoalNotReached)
    }

    fn update_goal(&mut self) {
        let position = [self.status.player[0], self.status.player[2]];
        let goal = &self.scene.objects()[self.goal_index];
        self.status.won |= goal.overlaps_footprint(position, 0.0);
    }
}

/// The player's body for scene logic: its box, facing its heading.
pub fn player_subject(profile: &CharacterProfile, motor: &CharacterMotor) -> Subject {
    let [x, z] = motor.heading();
    Subject {
        center: motor.body(profile).center(),
        half_extents: motor.shape(profile).half_extents(),
        facing: [x, 0., z],
    }
}

#[cfg(test)]
mod tests;

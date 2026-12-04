//! A small game using Steelgum's scene format and coordinates.
//!
//! The scene's data does the rest: the plate is an `activate` trigger and
//! the door a `mover`, run by `steelgum::logic`, and the lever beside the
//! door is an interactable that opens it too. The game owns only walking,
//! collision with the scene where it is now, and the goal.

use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use serde::Serialize;
use steelgum::input::InputConfig;
use steelgum::logic::{Logic, LogicError};
use steelgum::subject::Subject;
use steelgum::{Scene, SceneError, SceneObject};
use thiserror::Error;

pub const STEP: Duration = Duration::from_millis(20);
pub const PLAYER_ID: &str = "player";
pub const GOAL_ID: &str = "goal";
/// The scene the game plays when it runs outside a project.
pub const DEMO_SCENE: &str = include_str!("../scenes/room.json");

const WALK_SPEED: f32 = 2.8;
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
    #[error("the door game's input actions are invalid: {0}")]
    Input(serde_json::Error),
}

/// The door game's input actions, for projects that declare none, such as
/// starter projects that play the bundled door game.
pub fn input() -> Result<InputConfig, GameError> {
    serde_json::from_str(include_str!("../input.json")).map_err(GameError::Input)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Status {
    pub player: [f32; 3],
    pub won: bool,
}

pub struct DoorGame {
    scene: Scene,
    start: [f32; 3],
    player_half_extents: [f32; 3],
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
        let player = &scene.objects()[find(PLAYER_ID)?];
        let start = player.center;
        let player_half_extents = player.size.map(|size| size / 2.);
        let mut game = Self {
            scene,
            start,
            player_half_extents,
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

    /// The player's body, facing ahead along -Z, for scene logic.
    pub fn subject(&self) -> Subject {
        Subject {
            center: self.status.player,
            half_extents: self.player_half_extents,
            facing: [0., 0., -1.],
        }
    }

    pub fn restart(&mut self) {
        self.status = Status {
            player: self.start,
            won: false,
        };
        self.update_goal();
    }

    /// Advances one simulation step, with input in world X and Z
    /// directions, colliding with the scene where `logic` has moved it.
    pub fn step(&mut self, input: [f32; 2], logic: &Logic) {
        let [x, z] = input.map(|axis| {
            if axis.is_finite() {
                axis.clamp(-1.0, 1.0)
            } else {
                0.0
            }
        });
        let scale = WALK_SPEED * STEP.as_secs_f32() / x.hypot(z).max(1.0);
        let [old_x, y, old_z] = self.status.player;
        let next_x = old_x + x * scale;
        let next_z = old_z + z * scale;
        let x = if self.blocked([next_x, y, old_z], logic) {
            old_x
        } else {
            next_x
        };
        let z = if self.blocked([x, y, next_z], logic) {
            old_z
        } else {
            next_z
        };
        self.status.player = [x, y, z];
        self.update_goal();
    }

    /// Put the player's feet at world X and Z, as a capture shot does.
    pub fn place_player(&mut self, position: [f32; 2]) {
        let [x, z] = position;
        self.status.player = [x, self.start[1], z];
        self.update_goal();
    }

    /// Walk ahead until the plate opens the door and the goal is reached,
    /// stepping the scene logic as the runner does.
    pub fn run_demo(&mut self) -> Result<(), GameError> {
        self.restart();
        let mut logic = Logic::new(&self.scene)?;
        for _ in 0..DEMO_STEPS {
            self.step([0.0, -1.0], &logic);
            logic.step(STEP.as_secs_f32(), Some(&self.subject()), &[]);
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

    fn blocked(&self, center: [f32; 3], logic: &Logic) -> bool {
        let body = Subject {
            center,
            ..self.subject()
        };
        self.scene
            .objects()
            .iter()
            .any(|object| blocks(object, &body, logic))
    }
}

fn blocks(object: &SceneObject, body: &Subject, logic: &Logic) -> bool {
    object.id != PLAYER_ID && object.solid && body.overlaps(object, logic.position(object))
}

#[cfg(test)]
mod tests;

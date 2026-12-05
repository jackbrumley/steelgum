//! The state a game publishes, and where its systems plug into the runner.

use std::sync::Arc;

use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use serde::Serialize;
use serde_json::{Map, Value};
use steelgum::declaration::{GameDeclaration, StateKey};

use super::capture::ShotStage;
use crate::input::InputActionsSystems;
use steelgum_platform::error_chain::ErrorChain;

/// Where game systems run in the runner's frame.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunnerSystems {
    /// `PreUpdate`, after input actions resolve: the game applies the
    /// capture shot on screen, such as placing its player.
    StageShot,
    /// `PostUpdate`: the game writes its declared state.
    PublishState,
    /// `PostUpdate`, after publishing: captures, playtests and telemetry read it.
    Collect,
}

/// The values the game published this run, checked against its declaration.
#[derive(Resource)]
pub struct GameState {
    declaration: Arc<GameDeclaration>,
    values: Map<String, Value>,
    /// Values that could not be published, by key.
    problems: Vec<String>,
}

impl GameState {
    pub(crate) fn new(declaration: Arc<GameDeclaration>) -> Self {
        Self {
            declaration,
            values: Map::new(),
            problems: Vec::new(),
        }
    }

    /// Publish a declared value. The key's type fixes the value's type.
    pub fn set<T: Serialize>(&mut self, key: StateKey<T>, value: &T) {
        let name = key.key();
        if !self.declaration.state.contains_key(name) {
            self.problem(format!(
                "/{name}: is published but not declared in the game's setup"
            ));
            return;
        }
        match serde_json::to_value(value) {
            Ok(value) => {
                self.values.insert(name.to_owned(), value);
            }
            Err(error) => self.problem(format!(
                "/{name}: could not be written as JSON: {}",
                ErrorChain(&error)
            )),
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn values(&self) -> &Map<String, Value> {
        &self.values
    }

    pub fn declaration(&self) -> &GameDeclaration {
        &self.declaration
    }

    /// The published values and every problem with them, including values
    /// that break their declared schema, as `pointer: message`.
    pub fn checked(&self) -> (Map<String, Value>, Vec<String>) {
        let mut problems = self.problems.clone();
        problems.extend(
            self.declaration
                .check_state(&self.values)
                .into_iter()
                .map(|problem| problem.to_string()),
        );
        (self.values.clone(), problems)
    }

    /// Each problem is reported once, however often the game repeats it.
    fn problem(&mut self, message: String) {
        if !self.problems.contains(&message) {
            steelgum_platform::log::error(format_args!("Steelgum runner: state {message}"));
            self.problems.push(message);
        }
    }
}

/// How a game plugs its systems into the runner.
pub trait RunnerApp {
    /// Systems that write the game's declared state with [`GameState::set`],
    /// every frame in `PostUpdate`.
    fn publish_state<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self;

    /// Systems that apply the current capture shot, read from
    /// [`ShotStage`]. They run only while a capture is in progress.
    fn stage_shots<M>(&mut self, systems: impl IntoScheduleConfigs<ScheduleSystem, M>)
    -> &mut Self;
}

impl RunnerApp for App {
    fn publish_state<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        self.add_systems(PostUpdate, systems.in_set(RunnerSystems::PublishState))
    }

    fn stage_shots<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        let systems: ScheduleConfigs<ScheduleSystem> = systems.run_if(resource_exists::<ShotStage>);
        self.add_systems(PreUpdate, systems.in_set(RunnerSystems::StageShot))
    }
}

/// Order the runner's sets.
pub(crate) fn configure(app: &mut App) {
    app.configure_sets(
        PreUpdate,
        RunnerSystems::StageShot.after(InputActionsSystems),
    )
    .configure_sets(
        PostUpdate,
        (RunnerSystems::PublishState, RunnerSystems::Collect).chain(),
    );
}

#[cfg(test)]
mod tests {
    use steelgum::declaration::DeclarationBuilder;

    use super::*;

    const OPEN: StateKey<bool> = StateKey::new("door.open", "");
    const COUNT: StateKey<u32> = StateKey::new("doors-opened", "");

    #[test]
    fn publishes_declared_values_and_reports_undeclared_ones_once() {
        let declaration = DeclarationBuilder::default().state(OPEN).build().unwrap();
        let mut state = GameState::new(Arc::new(declaration));
        state.set(OPEN, &true);
        state.set(COUNT, &2);
        state.set(COUNT, &3);
        assert_eq!(state.get("door.open"), Some(&Value::Bool(true)));
        assert!(state.get("doors-opened").is_none());
        let (values, problems) = state.checked();
        assert_eq!(values.len(), 1);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("not declared"));
    }
}

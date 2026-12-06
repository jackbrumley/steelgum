//! Lockstep time and scripted input for captures and playtests.
//!
//! Every frame advances the game by exactly one fixed simulation tick,
//! however fast the frame was. With the real clock a slow or uneven frame
//! ran one, two or no ticks, so a scripted walk covered a different
//! distance from its replay. Scripted input presses each action's first
//! binding without modifiers, so the game reads it like a player's keys.
//! Analog holds and view turns go through `InputActions`, and game commands
//! through the `GameCommand` message, in the same frame.

use std::time::{Duration, Instant};

use bevy::input::InputSystems;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use steelgum::input::{ActionId, Input, InputMap, Wheel};

use super::commands::GameCommand;
use crate::input::{InputActions, InputActionsSystems, key_code, mouse_button};
use steelgum_platform::error_chain::ErrorChain;

/// Advance one fixed step per frame and press scripted input.
pub(crate) fn plugin(app: &mut App, step: Duration) {
    app.insert_resource(TimeUpdateStrategy::ManualDuration(step))
        .init_resource::<ScriptedInput>()
        .add_systems(
            PreUpdate,
            press_input
                .in_set(PressInput)
                .after(InputSystems)
                .before(InputActionsSystems),
        );
}

/// The `PreUpdate` system that presses [`ScriptedInput`]. Choose the
/// inputs before it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PressInput;

/// The input to give the game this frame.
#[derive(Default, Resource)]
pub(crate) struct ScriptedInput {
    /// Bindings held at full strength.
    pub pressed: Vec<Input>,
    /// Actions held at an analog strength, already checked to be from 0 to 1.
    pub analog: Vec<(ActionId, f32)>,
    /// The view turn for this frame, `[yaw left, pitch up]` in degrees.
    pub turn: [f32; 2],
    /// Game commands to deliver this frame, taken when delivered.
    pub commands: Vec<GameCommand>,
}

impl ScriptedInput {
    /// Hold nothing, turn nothing and issue nothing.
    pub fn clear(&mut self) {
        self.pressed.clear();
        self.analog.clear();
        self.turn = [0.; 2];
        self.commands.clear();
    }
}

/// Look up each action's first binding without modifiers.
pub(crate) fn resolve(map: &InputMap, actions: &[String]) -> Result<Vec<Input>, String> {
    actions
        .iter()
        .map(|id| {
            let action = map
                .action_by_label(id)
                .map_err(|error| format!("Input action {id:?}: {}", ErrorChain(&error)))?;
            map.bindings(action)
                .iter()
                .find(|binding| binding.modifiers.is_empty())
                .map(|binding| binding.input)
                .ok_or_else(|| format!("Input action {id:?} has no binding without modifiers"))
        })
        .collect()
}

/// Hold the scripted inputs before Steelgum turns keys into actions. A
/// wheel input scrolls one notch when it starts. Analog holds and the turn
/// go to the input actions; commands go to the game.
fn press_input(
    mut scripted: ResMut<ScriptedInput>,
    actions: Option<ResMut<InputActions>>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut scroll: ResMut<AccumulatedMouseScroll>,
    mut commands: MessageWriter<GameCommand>,
    mut held: Local<Vec<Input>>,
) -> Result {
    commands.write_batch(std::mem::take(&mut scripted.commands));
    let analog_or_turn = !scripted.analog.is_empty() || scripted.turn != [0.; 2];
    match actions {
        Some(mut actions) => {
            actions.end_holds();
            for (action, strength) in &scripted.analog {
                actions.hold(*action, *strength)?;
            }
            actions.turn(scripted.turn);
        }
        // Playtests refuse such a route before it starts, so this is a runner defect.
        None if analog_or_turn => {
            return Err("scripted input holds or turns, but the game has no input actions".into());
        }
        None => {}
    }
    let wanted = &scripted.pressed;
    for input in held.iter().filter(|input| !wanted.contains(input)) {
        match *input {
            Input::Key(key) => keys.release(key_code(key)),
            Input::Mouse(button) => mouse.release(mouse_button(button)),
            Input::Wheel(_) => {}
        }
    }
    for input in wanted {
        match *input {
            Input::Key(key) => keys.press(key_code(key)),
            Input::Mouse(button) => mouse.press(mouse_button(button)),
            Input::Wheel(wheel) if !held.contains(input) => {
                scroll.unit = MouseScrollUnit::Line;
                scroll.delta.y += match wheel {
                    Wheel::Up => 1.,
                    Wheel::Down => -1.,
                };
            }
            Input::Wheel(_) => {}
        }
    }
    held.clone_from(wanted);
    Ok(())
}

/// Wall time between the starts of consecutive frames. The engine clock
/// runs in fixed steps here, so it cannot measure a frame.
#[derive(Default, Resource)]
pub(crate) struct FrameClock {
    started: Option<Instant>,
    /// The previous frame's duration, known once this frame starts.
    pub previous: Option<Duration>,
}

pub(crate) fn clock_plugin(app: &mut App) {
    app.init_resource::<FrameClock>()
        .add_systems(First, tick_clock);
}

fn tick_clock(mut clock: ResMut<FrameClock>) {
    let now = Instant::now();
    clock.previous = clock.started.map(|started| now - started);
    clock.started = Some(now);
}

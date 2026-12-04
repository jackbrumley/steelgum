//! Lockstep time and scripted input for captures and playtests.
//!
//! Every frame advances the game by exactly one fixed simulation tick,
//! however fast the frame was. With the real clock a slow or uneven frame
//! ran one, two or no ticks, so a scripted walk covered a different
//! distance from its replay. Scripted input presses each action's first
//! binding without modifiers, so the game reads it like a player's keys.

use std::time::{Duration, Instant};

use bevy::input::InputSystems;
use bevy::input::mouse::{AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use steelgum::input::{Input, InputMap, Wheel};

use crate::input::{InputActionsSystems, key_code, mouse_button};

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

/// The inputs to hold this frame.
#[derive(Default, Resource)]
pub(crate) struct ScriptedInput {
    pub pressed: Vec<Input>,
}

/// Look up each action's first binding without modifiers.
pub(crate) fn resolve(map: &InputMap, actions: &[String]) -> Result<Vec<Input>, String> {
    actions
        .iter()
        .map(|id| {
            let action = map
                .action(id)
                .map_err(|error| format!("Input action {id:?}: {error}"))?;
            map.bindings(action)
                .iter()
                .find(|binding| binding.modifiers.is_empty())
                .map(|binding| binding.input)
                .ok_or_else(|| format!("Input action {id:?} has no binding without modifiers"))
        })
        .collect()
}

/// Hold the scripted inputs before Steelgum turns keys into actions. A
/// wheel input scrolls one notch when it starts.
fn press_input(
    scripted: Res<ScriptedInput>,
    mut keys: ResMut<ButtonInput<KeyCode>>,
    mut mouse: ResMut<ButtonInput<MouseButton>>,
    mut scroll: ResMut<AccumulatedMouseScroll>,
    mut held: Local<Vec<Input>>,
) {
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

//! Playtest mode: play a scripted route in the real game, headless, one
//! fixed tick per frame, and report on the game's declared state.
//!
//! The runner drives the app's frames itself rather than running its loop,
//! so a route plays as fast as the game's systems allow and stops exactly
//! after its last tick. See `steelgum::playtest::scripted` for the route.

use std::path::Path;
use std::time::{Duration, Instant};

use bevy::app::PluginsState;
use bevy::prelude::*;
use serde_json::json;
use steelgum::frame_times::FrameTimes;
use steelgum::input::{ActionId, Input};
use steelgum::playtest::Report;
use steelgum::playtest::RouteNames;
use steelgum::playtest::report::Assertion;
use steelgum::playtest::scripted::{Expectation, ScriptedRoute, transition_assertion};
use steelgum::playtest::trace::StateTrace;

use super::commands::GameCommand;
use super::events::{FixedTick, GameEvents};
use super::lockstep::{ScriptedInput, resolve};
use super::rules_only::SkippedAssets;
use super::state::GameState;
use crate::input::InputActions;
use steelgum_platform::error_chain::ErrorChain;

/// Frames the runner gives the game to start before the route's first tick.
const START_FRAMES: u32 = 1;

/// Finish building the app and run its startup frame, as `App::run` would.
pub(crate) fn start(app: &mut App) -> Result<(), String> {
    while app.plugins_state() == PluginsState::Adding {
        bevy::tasks::tick_global_task_pools_on_main_thread();
    }
    app.finish();
    app.cleanup();
    for _ in 0..START_FRAMES {
        update(app)?;
    }
    Ok(())
}

/// One frame, failing when the game asked to exit with an error.
fn update(app: &mut App) -> Result<(), String> {
    app.update();
    match app.should_exit() {
        Some(AppExit::Error(code)) => Err(format!("the game exited with code {code}")),
        _ => Ok(()),
    }
}

/// Whether a playtest records its state timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tracing {
    Off,
    On,
}

/// Play a route to its end and report. `scene` is the project-relative
/// scene the route starts in.
pub(crate) fn play(
    app: &mut App,
    route: &ScriptedRoute,
    names: &RouteNames,
    scene: &Path,
    scene_sha256: &str,
    tracing: Tracing,
) -> Result<Report, String> {
    let inputs = resolve_steps(app, route)?;
    let mut assertions = Vec::new();
    let mut samples = Vec::new();
    let mut trace = match tracing {
        Tracing::On => Some(StateTrace::new(tick(app), state_values(app))),
        Tracing::Off => None,
    };
    for (index, (step, input)) in route.steps.iter().zip(inputs).enumerate() {
        if let Some(trace) = &mut trace {
            trace.begin_step(index, step);
        }
        let mut scripted = app.world_mut().resource_mut::<ScriptedInput>();
        scripted.pressed = input.pressed;
        scripted.analog = input.analog;
        scripted.commands = step
            .commands
            .iter()
            .map(|command| GameCommand {
                name: command.command.clone(),
                arguments: command.arguments.clone(),
            })
            .collect();
        for step_tick in 0..step.ticks {
            app.world_mut().resource_mut::<ScriptedInput>().turn = step.turn_at(step_tick);
            let before = tick(app);
            let started = Instant::now();
            update(app)?;
            samples.push(started.elapsed());
            if tick(app) != before + 1 {
                return Err(format!(
                    "a frame ran {} fixed ticks instead of one; the runner's lockstep is broken",
                    tick(app) - before
                ));
            }
            if let Some(trace) = &mut trace {
                trace.record(tick(app), state_values(app));
            }
        }
        let at = tick(app);
        if let Some(trace) = &mut trace {
            trace.end_step(at);
        }
        assertions.extend(expect(app, &step.expect, Some(at), names));
    }
    app.world_mut().resource_mut::<ScriptedInput>().clear();
    if let Some(skipped) = app.world().get_resource::<SkippedAssets>() {
        steelgum_platform::log::info(format_args!(
            "Rules-only playtest: {} asset file(s) the game asked for were not read",
            skipped.count()
        ));
    }
    assertions.extend(expect(app, &route.expect, None, names));
    let events = app.world().resource::<GameEvents>();
    if let Some(expected) = &route.expected_transitions {
        assertions.insert(
            0,
            transition_assertion(expected, events.transitions(), names),
        );
    }
    let passed = assertions.iter().all(|assertion| assertion.passed);
    let (state, state_problems) = app.world().resource::<GameState>().checked();
    let scenes: Vec<_> = std::iter::once(json!({"scene": scene, "sha256": scene_sha256}))
        .chain(events.visited().iter().map(|visited| json!(visited)))
        .collect();
    let report = json!({
        "scene_sha256": scene_sha256,
        "ticks": tick(app),
        // A scripted route's goal is every expectation it states.
        "goal_reached": passed,
        "events": [],
        "scene_events": events.events(),
        "scenes": scenes,
        "transitions": events.transitions(),
        "assertions": assertions,
        "state": state,
        "state_problems": state_problems,
        "frame_times": FrameTimes::from_samples(&samples),
        "mode": route.mode,
        "timeline": trace.map(StateTrace::finish),
    });
    serde_json::from_value(report)
        .map_err(|error| format!("Could not build the report: {}", ErrorChain(&error)))
}

/// One route step's input, resolved against the game's input map.
#[derive(Default)]
struct StepInput {
    /// Bindings held at full strength.
    pressed: Vec<Input>,
    /// Actions held at a strength between 0 and 1.
    analog: Vec<(ActionId, f32)>,
}

/// Each step's full-strength bindings and analog holds, from the game's
/// input map. A route that holds or turns needs input actions.
fn resolve_steps(app: &App, route: &ScriptedRoute) -> Result<Vec<StepInput>, String> {
    let map = app
        .world()
        .get_resource::<InputActions>()
        .map(|actions| actions.map().clone());
    let mut inputs = Vec::new();
    for step in &route.steps {
        let drives_input =
            !step.actions.is_empty() || !step.analog.is_empty() || step.turn_degrees.is_some();
        let Some(map) = &map else {
            if drives_input {
                return Err(
                    "The route drives input actions or turns the view, but the project declares no input actions"
                        .into(),
                );
            }
            inputs.push(StepInput::default());
            continue;
        };
        let analog = step
            .analog
            .iter()
            .map(|(id, strength)| {
                map.action_by_label(id)
                    .map(|action| (action, *strength))
                    .map_err(|error| format!("Input action {id:?}: {}", ErrorChain(&error)))
            })
            .collect::<Result<_, _>>()?;
        inputs.push(StepInput {
            pressed: resolve(map, &step.actions)?,
            analog,
        });
    }
    Ok(inputs)
}

fn state_values(app: &App) -> &serde_json::Map<String, serde_json::Value> {
    app.world().resource::<GameState>().values()
}

fn tick(app: &App) -> u32 {
    app.world().resource::<FixedTick>().0
}

fn expect(
    app: &App,
    expectations: &[Expectation],
    at: Option<u32>,
    names: &RouteNames,
) -> Vec<Assertion> {
    let state = app.world().resource::<GameState>();
    let events = app.world().resource::<GameEvents>();
    expectations
        .iter()
        .map(|expectation| expectation.evaluate(state.values(), events.events(), at, names))
        .collect()
}

/// The wall time of the whole route, for the log.
pub(crate) fn describe(report: &Report) -> String {
    let duration = report.frame_times.map_or(Duration::ZERO, |times| {
        Duration::from_secs_f64(times.mean_ms * f64::from(times.frames) / 1000.)
    });
    format!(
        "Played {} ticks in {:.2} s · {}",
        report.ticks,
        duration.as_secs_f64(),
        if report.goal_reached {
            "passed"
        } else {
            "failed"
        }
    )
}

#[cfg(test)]
#[path = "playtest_tests.rs"]
mod tests;

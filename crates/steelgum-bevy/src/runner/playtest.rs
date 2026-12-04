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
use steelgum::playtest::Report;
use steelgum::playtest::report::Assertion;
use steelgum::playtest::scripted::{Expectation, ScriptedRoute, transition_assertion};

use super::events::{FixedTick, GameEvents};
use super::lockstep::{ScriptedInput, resolve};
use super::state::GameState;
use crate::input::InputActions;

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

/// Play a route to its end and report. `scene` is the project-relative
/// scene the route starts in.
pub(crate) fn play(
    app: &mut App,
    route: &ScriptedRoute,
    scene: &Path,
    scene_sha256: &str,
) -> Result<Report, String> {
    let map = app
        .world()
        .get_resource::<InputActions>()
        .map(|actions| actions.map().clone());
    let mut inputs = Vec::new();
    for step in &route.steps {
        inputs.push(match (&map, step.actions.is_empty()) {
            (_, true) => Vec::new(),
            (Some(map), false) => resolve(map, &step.actions)?,
            (None, false) => {
                return Err(
                    "The route presses input actions, but the project declares none".into(),
                );
            }
        });
    }
    let mut assertions = Vec::new();
    let mut samples = Vec::new();
    for (step, pressed) in route.steps.iter().zip(inputs) {
        app.world_mut().resource_mut::<ScriptedInput>().pressed = pressed;
        for _ in 0..step.ticks {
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
        }
        let at = tick(app);
        assertions.extend(expect(app, &step.expect, Some(at)));
    }
    app.world_mut()
        .resource_mut::<ScriptedInput>()
        .pressed
        .clear();
    assertions.extend(expect(app, &route.expect, None));
    let events = app.world().resource::<GameEvents>();
    if let Some(expected) = &route.expected_transitions {
        assertions.insert(0, transition_assertion(expected, events.transitions()));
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
    });
    serde_json::from_value(report).map_err(|error| format!("Could not build the report: {error}"))
}

fn tick(app: &App) -> u32 {
    app.world().resource::<FixedTick>().0
}

fn expect(app: &App, expectations: &[Expectation], at: Option<u32>) -> Vec<Assertion> {
    let state = app.world().resource::<GameState>();
    let events = app.world().resource::<GameEvents>();
    expectations
        .iter()
        .map(|expectation| expectation.evaluate(state.values(), events.events(), at))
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

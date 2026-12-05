//! Capture mode: show each listed shot in the running game and save a
//! screenshot of it, with the game's state and frame times beside it.
//!
//! The runner owns the timing: the first shot's warm-up, each shot's wait,
//! the input script and its step screenshots. The game applies the shot on
//! screen in a [`super::RunnerApp::stage_shots`] system that reads
//! [`ShotStage`], such as placing its player at `position` and facing the
//! view. Each frame is one fixed tick (see `lockstep`).

use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::view::screenshot::save_to_disk;
use steelgum::capture::{
    CaptureResults, RESULTS_FILE, RESULTS_VERSION, ScreenshotResult, Shot, ShotList,
};
use steelgum::frame_times::FrameTimes;
use steelgum::input::Input;

use super::lockstep::{FrameClock, PressInput, ScriptedInput, resolve};
use super::state::{GameState, RunnerSystems};
use crate::capture::OffscreenTarget;
use crate::input::{InputActions, InputActionsSystems};
use steelgum_platform::error_chain::ErrorChain;

/// Frames to wait for every screenshot file before giving up.
const SAVE_TIMEOUT_FRAMES: u32 = 600;

/// The shot on screen, for the game's staging systems.
#[derive(Clone, Debug, Resource)]
pub struct ShotStage {
    pub shot: Shot,
    /// Frames of this shot already shown, counted from zero.
    pub frame: u32,
    /// The first shot, which waits for assets to load.
    pub first: bool,
}

impl ShotStage {
    /// The runner still places the player: the shot has no script, or the
    /// script has not started. Place the player and set the view while true.
    pub fn placing(&self) -> bool {
        self.shot.placing(self.frame, self.first)
    }

    /// The view's yaw and pitch in degrees, turning through the script.
    pub fn view_degrees(&self) -> [f32; 2] {
        self.shot.view_at(self.frame, self.first)
    }

    /// The shot's first frame, for one-off changes such as equipping an item.
    pub fn starting(&self) -> bool {
        self.frame == 0
    }
}

/// Where a capture run is.
enum Progress {
    /// Showing shot `index`.
    Shooting {
        index: usize,
        frame: u32,
    },
    /// Every screenshot is requested; waiting for the files.
    Saving {
        waited: u32,
    },
    Finished,
}

#[derive(Resource)]
pub(crate) struct CaptureRun {
    list: ShotList,
    directory: PathBuf,
    progress: Progress,
    /// Each shot's steps' inputs, resolved from the input map at startup.
    inputs: Vec<Vec<Vec<Input>>>,
    samples: Vec<Duration>,
    saved: Vec<PathBuf>,
    results: Vec<ScreenshotResult>,
}

impl CaptureRun {
    pub(crate) fn new(list: ShotList, directory: PathBuf) -> Self {
        Self {
            list,
            directory,
            progress: Progress::Shooting { index: 0, frame: 0 },
            inputs: Vec::new(),
            samples: Vec::new(),
            saved: Vec::new(),
            results: Vec::new(),
        }
    }
}

pub(crate) fn plugin(app: &mut App, run: CaptureRun) {
    app.insert_resource(run)
        .add_systems(Startup, resolve_inputs)
        .add_systems(PreUpdate, choose_input.before(PressInput))
        .add_systems(
            PreUpdate,
            stage
                .after(InputActionsSystems)
                .before(RunnerSystems::StageShot),
        )
        .add_systems(
            PostUpdate,
            (advance, finish).chain().in_set(RunnerSystems::Collect),
        );
}

fn resolve_inputs(
    mut run: ResMut<CaptureRun>,
    actions: Option<Res<InputActions>>,
    mut exit: MessageWriter<AppExit>,
) {
    let mut inputs = Vec::new();
    for shot in &run.list.shots {
        let mut steps = Vec::new();
        for step in &shot.input {
            let pressed = match (&actions, step.actions.is_empty()) {
                (_, true) => Ok(Vec::new()),
                (Some(actions), false) => resolve(actions.map(), &step.actions),
                (None, false) => Err(format!(
                    "Shot {:?} presses input actions, but the project declares none",
                    shot.name
                )),
            };
            match pressed {
                Ok(pressed) => steps.push(pressed),
                Err(message) => {
                    steelgum_platform::log::error(format_args!("Steelgum runner: {message}"));
                    exit.write(AppExit::error());
                    return;
                }
            }
        }
        inputs.push(steps);
    }
    run.inputs = inputs;
}

/// Hold the inputs of the step playing this frame.
fn choose_input(run: Res<CaptureRun>, mut scripted: ResMut<ScriptedInput>) {
    let Progress::Shooting { index, frame } = run.progress else {
        scripted.clear();
        return;
    };
    let shot = &run.list.shots[index];
    let playing = shot
        .step_at(frame, index == 0)
        .and_then(|(step, _)| run.inputs.get(index)?.get(step));
    match playing {
        Some(pressed) => scripted.pressed.clone_from(pressed),
        // Placing the player, or waiting after the script: hold nothing.
        None => scripted.clear(),
    }
}

/// Show the game the shot on screen.
fn stage(mut commands: Commands, run: Res<CaptureRun>) {
    match run.progress {
        Progress::Shooting { index, frame } => commands.insert_resource(ShotStage {
            shot: run.list.shots[index].clone(),
            frame,
            first: index == 0,
        }),
        Progress::Saving { .. } | Progress::Finished => commands.remove_resource::<ShotStage>(),
    }
}

/// Count the frame, take any screenshot that is due and move to the next shot.
fn advance(
    mut commands: Commands,
    mut run: ResMut<CaptureRun>,
    state: Res<GameState>,
    clock: Res<FrameClock>,
    offscreen: Option<Res<OffscreenTarget>>,
) {
    let Progress::Shooting { index, frame } = run.progress else {
        return;
    };
    let first = index == 0;
    let shot = run.list.shots[index].clone();
    if frame >= shot.measured_from(first)
        && let Some(previous) = clock.previous
    {
        run.samples.push(previous);
    }
    let done = frame + 1;
    if let Some(name) = shot
        .step_ending(done, first)
        .and_then(|step| step.shot.clone())
    {
        screenshot(&mut commands, &mut run, &state, offscreen.as_deref(), &name);
    }
    let next = if done >= shot.length(first) {
        screenshot(
            &mut commands,
            &mut run,
            &state,
            offscreen.as_deref(),
            &shot.name,
        );
        if index + 1 < run.list.shots.len() {
            Progress::Shooting {
                index: index + 1,
                frame: 0,
            }
        } else {
            Progress::Saving { waited: 0 }
        }
    } else {
        Progress::Shooting { index, frame: done }
    };
    run.progress = next;
}

fn screenshot(
    commands: &mut Commands,
    run: &mut CaptureRun,
    state: &GameState,
    offscreen: Option<&OffscreenTarget>,
    name: &str,
) {
    let path = run.directory.join(format!("{name}.png"));
    commands
        .spawn(crate::capture::screenshot(offscreen))
        .observe(save_to_disk(path.clone()));
    run.saved.push(path);
    let (values, problems) = state.checked();
    let samples = std::mem::take(&mut run.samples);
    run.results.push(ScreenshotResult {
        name: name.to_owned(),
        state: values,
        state_problems: problems,
        frame_times: FrameTimes::from_samples(&samples),
    });
}

/// Once every file exists, write the results, print each path and exit.
fn finish(mut run: ResMut<CaptureRun>, mut exit: MessageWriter<AppExit>) {
    let Progress::Saving { waited } = run.progress else {
        return;
    };
    if !run.saved.iter().all(|path| path.is_file()) {
        if waited >= SAVE_TIMEOUT_FRAMES {
            let missing: Vec<_> = run.saved.iter().filter(|path| !path.is_file()).collect();
            steelgum_platform::log::error(format_args!(
                "Steelgum runner: screenshots were not written: {missing:?}"
            ));
            exit.write(AppExit::error());
            run.progress = Progress::Finished;
        } else {
            run.progress = Progress::Saving { waited: waited + 1 };
        }
        return;
    }
    run.progress = Progress::Finished;
    let results = CaptureResults {
        version: RESULTS_VERSION,
        screenshots: std::mem::take(&mut run.results),
    };
    let path = run.directory.join(RESULTS_FILE);
    let written = serde_json::to_vec_pretty(&results)
        .map_err(|error| ErrorChain(&error).to_string())
        .and_then(|json| {
            std::fs::write(&path, json).map_err(|error| ErrorChain(&error).to_string())
        });
    if let Err(message) = written {
        steelgum_platform::log::error(format_args!(
            "Steelgum runner: could not write {}: {message}",
            path.display()
        ));
        exit.write(AppExit::error());
        return;
    }
    for saved in &run.saved {
        println!("{}", saved.display());
    }
    exit.write(AppExit::Success);
}

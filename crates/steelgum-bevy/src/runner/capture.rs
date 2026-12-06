//! Capture mode: show each listed shot in the running game and save a
//! screenshot of it, with the game's state and frame times beside it.
//!
//! The runner owns the timing: the first shot's warm-up, each shot's wait,
//! the input script and its step screenshots. The game applies the shot on
//! screen in a [`super::RunnerApp::stage_shots`] system that reads
//! [`ShotStage`], such as placing its player at `position` and facing the
//! view. Each frame is one fixed tick (see `lockstep`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::view::screenshot::{ScreenshotCaptured, save_to_disk};
use steelgum::capture::visibility::blank_frame;
use steelgum::capture::{CaptureResults, RESULTS_FILE, ScreenshotResult, Shot, ShotList};
use steelgum::frame_times::FrameTimes;
use steelgum::input::Input;

use super::lockstep::{FrameClock, PressInput, ScriptedInput, resolve};
use super::state::{GameState, RunnerSystems};
use crate::capture::OffscreenTarget;
use crate::capture::id_pass::{
    IdPassFrame, IdPassPlugin, IdPassRequest, IdPassRequests, IdPassSystems, VisibilityReports,
};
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
    /// Screenshots requested last frame, whose frame time is known next.
    timing: Vec<String>,
}

/// Warnings about each saved image, by screenshot name, filled in as the
/// images come back from the GPU.
#[derive(Resource, Default)]
struct ImageChecks(HashMap<String, Vec<String>>);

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
            timing: Vec::new(),
        }
    }

    /// The screenshots taken when the current frame ends, with their shot.
    fn due(&self) -> Vec<(String, &Shot)> {
        let Progress::Shooting { index, frame } = self.progress else {
            return Vec::new();
        };
        let (shot, first, done) = (&self.list.shots[index], index == 0, frame + 1);
        let step = shot
            .step_ending(done, first)
            .and_then(|step| step.shot.clone());
        let own = (done >= shot.length(first)).then(|| shot.name.clone());
        step.into_iter()
            .chain(own)
            .map(|name| (name, shot))
            .collect()
    }

    /// Whether any shot asks for visibility reports.
    fn reports_visibility(&self) -> bool {
        self.list.shots.iter().any(Shot::reports_visibility)
    }
}

pub(crate) fn plugin(app: &mut App, run: CaptureRun) {
    // The ID pass costs nothing unless a shot asks for a report.
    if run.reports_visibility() {
        app.add_plugins(IdPassPlugin).add_systems(
            PostUpdate,
            turn_on_id_pass
                .before(IdPassSystems)
                .before(RunnerSystems::Collect),
        );
    }
    app.insert_resource(run)
        .init_resource::<ImageChecks>()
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
            (time_frames, advance, finish)
                .chain()
                .in_set(RunnerSystems::Collect),
        );
}

/// Render the ID pass on frames that save a screenshot of a shot that asks
/// for a visibility report.
///
/// It also renders through the first shot's warm-up, whose frame times are
/// not measured: the GPU builds the ID pass's pipelines while it draws, so a
/// pass that rendered only on the frames it is read would come back empty.
fn turn_on_id_pass(run: Res<CaptureRun>, mut frame: ResMut<IdPassFrame>) {
    let warming_up = match run.progress {
        Progress::Shooting { index: 0, frame } => frame < run.list.shots[0].lead(true),
        _ => false,
    };
    frame.active = warming_up || run.due().iter().any(|(_, shot)| shot.reports_visibility());
}

/// The frame after a screenshot request renders it: record how long it took.
fn time_frames(mut run: ResMut<CaptureRun>, clock: Res<FrameClock>) {
    let (Some(previous), false) = (clock.previous, run.timing.is_empty()) else {
        return;
    };
    let milliseconds = (previous.as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
    for name in std::mem::take(&mut run.timing) {
        if let Some(result) = run.results.iter_mut().find(|result| result.name == name) {
            result.capture_frame_ms = Some(milliseconds);
        }
    }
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
    mut requests: Option<ResMut<IdPassRequests>>,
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
    let due: Vec<String> = run.due().into_iter().map(|(name, _)| name).collect();
    for name in due {
        screenshot(&mut commands, &mut run, &state, offscreen.as_deref(), &name);
        if shot.reports_visibility()
            && let Some(requests) = requests.as_deref_mut()
        {
            requests.0.push(IdPassRequest {
                name,
                focus: shot.focus.clone(),
            });
        }
    }
    let done = frame + 1;
    let next = if done >= shot.length(first) {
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
    let checked = name.to_owned();
    commands
        .spawn(crate::capture::screenshot(offscreen))
        .observe(save_to_disk(path.clone()))
        .observe(
            move |captured: On<ScreenshotCaptured>, mut checks: ResMut<ImageChecks>| {
                let warnings = match captured.image.data.as_deref() {
                    Some(rgba) => blank_frame(rgba).into_iter().collect(),
                    None => vec!["The screenshot was read back without pixels".to_owned()],
                };
                checks.0.insert(checked.clone(), warnings);
            },
        );
    run.saved.push(path);
    run.timing.push(name.to_owned());
    let (values, problems) = state.checked();
    let samples = std::mem::take(&mut run.samples);
    run.results.push(ScreenshotResult {
        name: name.to_owned(),
        state: values,
        state_problems: problems,
        frame_times: FrameTimes::from_samples(&samples),
        capture_frame_ms: None,
        warnings: Vec::new(),
        visibility: None,
    });
}

/// What is still on its way: screenshot files, image checks and the
/// visibility reports of shots that ask for one.
fn missing_outputs(
    run: &CaptureRun,
    checks: &ImageChecks,
    reports: Option<&VisibilityReports>,
) -> Vec<String> {
    let files = (run.saved.iter())
        .filter(|path| !path.is_file())
        .map(|path| path.display().to_string());
    let checked = (run.results.iter())
        .filter(|result| !checks.0.contains_key(&result.name))
        .map(|result| format!("{} (image check)", result.name));
    let reported = run
        .list
        .shots
        .iter()
        .filter(|shot| shot.reports_visibility());
    let wanted: Vec<&str> = run
        .list
        .screenshots()
        .filter(|name| {
            reported.clone().any(|shot| {
                shot.name == *name
                    || shot
                        .input
                        .iter()
                        .any(|step| step.shot.as_deref() == Some(name))
            })
        })
        .collect();
    let unreported = wanted
        .into_iter()
        .filter(|name| !reports.is_some_and(|reports| reports.0.contains_key(*name)))
        .map(|name| format!("{name} (visibility report)"));
    files.chain(checked).chain(unreported).collect()
}

/// Once every file exists, write the results, print each path and exit.
fn finish(
    mut run: ResMut<CaptureRun>,
    mut checks: ResMut<ImageChecks>,
    mut reports: Option<ResMut<VisibilityReports>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Progress::Saving { waited } = run.progress else {
        return;
    };
    let missing = missing_outputs(&run, &checks, reports.as_deref());
    if !missing.is_empty() {
        if waited >= SAVE_TIMEOUT_FRAMES {
            steelgum_platform::log::error(format_args!(
                "Steelgum runner: screenshots were not finished: {}",
                missing.join(", ")
            ));
            exit.write(AppExit::error());
            run.progress = Progress::Finished;
        } else {
            run.progress = Progress::Saving { waited: waited + 1 };
        }
        return;
    }
    run.progress = Progress::Finished;
    let mut screenshots = std::mem::take(&mut run.results);
    for result in &mut screenshots {
        // Every screenshot has its check by now: `missing_outputs` waited for it.
        if let Some(warnings) = checks.0.remove(&result.name) {
            result.warnings = warnings;
        }
        let Some(report) = reports
            .as_deref_mut()
            .and_then(|reports| reports.0.remove(&result.name))
        else {
            continue;
        };
        match report {
            Ok(report) => result.visibility = Some(report),
            Err(message) => {
                steelgum_platform::log::error(format_args!(
                    "Steelgum runner: the visibility report of {} failed: {message}",
                    result.name
                ));
                exit.write(AppExit::error());
                return;
            }
        }
    }
    let results = CaptureResults::new(screenshots);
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

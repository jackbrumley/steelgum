//! Scripted playtests: JSON routes in a project's `playtests/` folder that a
//! game's runner plays headlessly and reports on.
//!
//! The editor, `cargo dev --playtest` and the `steelgum_run_playtest` MCP tool
//! all call [`run`], so a route builds, runs and passes or fails the same way
//! whichever tool started it. The runner is launched as
//! `RUNNER --scene SCENE --playtest ROUTE`, prints one JSON [`Report`] and
//! exits with a [`CheckExit`] code: 0 passed, 1 the route failed, anything
//! else it could not run.

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

use crate::check_exit::CheckExit;
use crate::job::{CargoBuild, Executable, JobControl, JobError, read_diagnostics, spawn, wait};
use crate::project::{ProjectError, ProjectManifest, resolve_project_path};
use crate::review::SceneReview;
use steelgum_platform::error_chain::ErrorChain;

pub mod history;
mod observed_route;
pub mod report;
pub mod scripted;
pub mod trace;

pub use observed_route::ObservedRoute;
pub use report::Report;

/// The project folder that holds playtest routes.
pub const ROUTE_DIRECTORY: &str = "playtests";
const REPORT_LIMIT: u64 = 1024 * 1024;
/// A state timeline can name every tick, so a traced report may be larger.
const TRACED_REPORT_LIMIT: u64 = 16 * 1024 * 1024;
/// The runner flag that adds a state timeline to the report.
pub const TRACE_STATE_FLAG: &str = "--trace-state";

#[derive(Debug, Error)]
pub enum PlaytestError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Job(#[from] JobError),
    #[error(transparent)]
    Links(#[from] crate::scene_links::LinkError),
    #[error("Could not read {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error("Could not read {path}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{action}")]
    Io {
        action: &'static str,
        source: io::Error,
    },
    #[error("{action}")]
    Json {
        action: &'static str,
        source: serde_json::Error,
    },
    #[error("{0}")]
    Invalid(String),
}

impl PlaytestError {
    fn io(action: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { action, source }
    }

    fn json(action: &'static str) -> impl FnOnce(serde_json::Error) -> Self {
        move |source| Self::Json { action, source }
    }
}

fn ensure(condition: bool, message: impl FnOnce() -> String) -> Result<(), PlaytestError> {
    if condition {
        Ok(())
    } else {
        Err(PlaytestError::Invalid(message()))
    }
}

/// The fields of a playtest route Steelgum reads. The game's runner owns the rest.
#[derive(Deserialize)]
pub(crate) struct RouteInfo {
    pub scene: Option<PathBuf>,
    #[serde(default)]
    pub expected_trigger: String,
    #[serde(default)]
    pub expected_door: String,
    #[serde(default)]
    pub expected_transitions: Vec<RouteTransition>,
    /// A scripted route that asks for a state timeline gets the larger report limit.
    #[serde(default)]
    pub trace_state: bool,
    /// A scripted route's steps, for the expectations they hold.
    #[serde(default)]
    pub steps: Vec<RouteStepInfo>,
    /// A scripted route's own expectations.
    #[serde(default)]
    pub expect: Vec<RouteExpectation>,
}

/// A scripted route step. The runner owns its other fields.
#[derive(Deserialize)]
pub(crate) struct RouteStepInfo {
    #[serde(default)]
    pub expect: Vec<RouteExpectation>,
}

/// The object and scene a scripted route's expectation names. The runner
/// owns its other fields.
#[derive(Deserialize)]
pub(crate) struct RouteExpectation {
    #[serde(default)]
    pub object: Option<String>,
    #[serde(default)]
    pub scene: Option<PathBuf>,
}

/// One declared transition: the exit crossed in `from` and the arrival
/// marker it lands on in `to`. The runner owns its other fields.
#[derive(Deserialize)]
pub(crate) struct RouteTransition {
    pub from: PathBuf,
    pub to: PathBuf,
    #[serde(default)]
    pub exit: Option<String>,
    #[serde(default)]
    pub arrival: Option<String>,
}

impl RouteInfo {
    /// The scenes a play of `route` starts from: its own scene and the
    /// scenes its `expected_transitions` name. [`LinkedScenes::reachable`]
    /// adds every scene their exits lead to.
    ///
    /// [`LinkedScenes::reachable`]: crate::scene_links::LinkedScenes::reachable
    pub(crate) fn seeds(&self, route: &Path) -> Result<Vec<PathBuf>, PlaytestError> {
        let mut seeds = vec![route_scene(route, self.scene.clone())?];
        for transition in &self.expected_transitions {
            seeds.extend([transition.from.clone(), transition.to.clone()]);
        }
        Ok(seeds)
    }

    /// Every expectation of a scripted route with its JSON Pointer: each
    /// step's, then the route's own.
    pub(crate) fn expectations(&self) -> impl Iterator<Item = (String, &RouteExpectation)> {
        let steps = self.steps.iter().enumerate().flat_map(|(step, entry)| {
            (entry.expect.iter().enumerate())
                .map(move |(at, expectation)| (format!("/steps/{step}/expect/{at}"), expectation))
        });
        steps.chain(
            (self.expect.iter().enumerate())
                .map(|(at, expectation)| (format!("/expect/{at}"), expectation)),
        )
    }
}

/// A finished run and, when Git still holds the exact scene the runner
/// tested, that scene's review for a viewport capture.
pub struct Outcome {
    pub reviewed: Option<SceneReview>,
    pub result: RunResult,
}

/// The evaluated result of one route, as saved in playtest history.
#[derive(Debug, Deserialize, Serialize)]
pub struct RunResult {
    pub route: PathBuf,
    pub scene: PathBuf,
    pub report: Report,
    pub passed: bool,
    pub expected_event: bool,
    pub expected_trigger: String,
    pub expected_door: String,
    /// The object to frame when inspecting the result.
    pub inspect: String,
    pub inspect_scene: PathBuf,
    /// The route file's fingerprint, present only when it did not change during the run.
    #[serde(default)]
    pub route_sha256: Option<String>,
}

/// The project's routes: JSON files directly inside `playtests/`, sorted.
pub fn routes(root: &Path) -> Result<Vec<PathBuf>, PlaytestError> {
    let directory = Path::new(ROUTE_DIRECTORY);
    match std::fs::symlink_metadata(root.join(directory)) {
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(PlaytestError::io("Could not access the playtests folder")(
                error,
            ));
        }
    }
    let directory_on_disk = resolve_project_path(root, directory)?;
    ensure(directory_on_disk.is_dir(), || {
        "Expected playtests to be a folder".to_owned()
    })?;
    let mut routes = Vec::new();
    let entries = std::fs::read_dir(directory_on_disk)
        .map_err(PlaytestError::io("Could not list the playtests folder"))?;
    for entry in entries {
        let entry = entry.map_err(PlaytestError::io("Could not list the playtests folder"))?;
        let file_type = entry
            .file_type()
            .map_err(PlaytestError::io("Could not list the playtests folder"))?;
        if file_type.is_file() && entry.path().extension().is_some_and(|ext| ext == "json") {
            routes.push(directory.join(entry.file_name()));
        }
    }
    routes.sort();
    Ok(routes)
}

/// The project's declared Cargo runner, which every playtest uses.
pub fn project_runner(worktree: &Path) -> Result<Executable, PlaytestError> {
    let manifest = ProjectManifest::discover(worktree)?
        .ok_or_else(|| PlaytestError::Invalid("The project's steelgum.json is missing".into()))?;
    let runner = manifest.runner.ok_or_else(|| {
        PlaytestError::Invalid(
            "This project does not declare a Cargo runner, so it has no playtests".into(),
        )
    })?;
    Ok(Executable::Cargo(CargoBuild {
        manifest: resolve_project_path(worktree, &runner.manifest)?,
        binary: runner.binary,
        toolchain: None,
    }))
}

fn check_door_pair(route: &Path, info: &RouteInfo) -> Result<(), PlaytestError> {
    ensure(
        info.expected_trigger.is_empty() == info.expected_door.is_empty(),
        || {
            format!(
                "{} must declare both expected_trigger and expected_door together",
                route.display()
            )
        },
    )
}

/// The scene a route plays: its `scene`, or `scenes/` and the route's file name.
fn route_scene(route: &Path, scene: Option<PathBuf>) -> Result<PathBuf, PlaytestError> {
    match scene {
        Some(scene) => Ok(scene),
        None => Ok(Path::new("scenes").join(
            route
                .file_name()
                .ok_or_else(|| PlaytestError::Invalid("Playtest route has no filename".into()))?,
        )),
    }
}

/// Check a route before it is saved: its scene must load, and the objects a
/// door route names must exist in a scene the route can reach. The game's
/// runner owns the other fields.
///
/// The runner follows `enter_scene` exits as the player crosses them, so a
/// trigger can fire in any scene linked from the starting scene. The scenes
/// named by `expected_transitions` are searched too, with their own links.
pub fn validate_route(root: &Path, route: &Path, text: &str) -> Result<(), PlaytestError> {
    let info: RouteInfo = serde_json::from_str(text).map_err(|source| PlaytestError::Parse {
        path: route.to_owned(),
        source,
    })?;
    check_door_pair(route, &info)?;
    let reachable = crate::scene_links::LinkedScenes::reachable(root, &info.seeds(route)?)?;
    for id in [&info.expected_trigger, &info.expected_door] {
        let found = reachable
            .iter()
            .any(|(_, file)| file.scene.object(id).is_some());
        ensure(id.is_empty() || found, || {
            let searched: Vec<String> = reachable
                .iter()
                .map(|(path, _)| path.display().to_string())
                .collect();
            format!(
                "{} names {id:?}, which is not found in any reachable scene (searched {})",
                route.display(),
                searched.join(", ")
            )
        })?;
    }
    Ok(())
}

pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, PlaytestError> {
    std::fs::read(path).map_err(|source| PlaytestError::Read {
        path: path.to_owned(),
        source,
    })
}

/// The SHA-256 of a file's bytes, as reports and the editor compare scenes.
pub fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_report(output: impl io::Read, limit: u64) -> Result<Vec<u8>, PlaytestError> {
    let mut buffer = Vec::new();
    output
        .take(limit + 1)
        .read_to_end(&mut buffer)
        .map_err(PlaytestError::io("Could not read the playtest report"))?;
    ensure(buffer.len() as u64 <= limit, || {
        format!("The playtest report exceeds {} MiB", limit / (1024 * 1024))
    })?;
    Ok(buffer)
}

/// Build the runner if needed, play one route and evaluate its report.
///
/// `route` is relative to `worktree`. `trace_state` adds the per-tick state
/// timeline even when the route does not ask for it (see [`trace`]).
/// Returns `None` when `control` cancels the job. A failing route is a
/// successful call whose result has `passed` set to false.
pub fn run(
    worktree: &Path,
    runner: &Executable,
    route: &Path,
    release: bool,
    trace_state: bool,
    control: &JobControl,
) -> Result<Option<Outcome>, PlaytestError> {
    let route_file = resolve_project_path(worktree, route)?;
    let route_bytes = read_file(&route_file)?;
    let info: RouteInfo =
        serde_json::from_slice(&route_bytes).map_err(|source| PlaytestError::Parse {
            path: route.to_owned(),
            source,
        })?;
    check_door_pair(route, &info)?;
    // A route that names its expected trigger and door is checked against
    // that door event, so it may report no assertions.
    let expects_door_event = !info.expected_trigger.is_empty();
    let original_route_sha256 = fingerprint(&route_bytes);
    drop(route_bytes);
    let scene = route_scene(route, info.scene.clone())?;
    let traced = trace_state || info.trace_state;
    let scene_file = resolve_project_path(worktree, &scene)?;
    let Some(executable) = runner.prepare(release, control)? else {
        return Ok(None);
    };
    if control.cancelled() {
        return Ok(None);
    }

    // The view preview is optional. The game still supplies its report when a scene
    // has a working version but Git cannot provide the reviewed version.
    let reviewed = SceneReview::from_git(worktree, &scene).ok();
    let mut command = crate::build::playtest_command(executable.as_os_str())
        .map_err(|error| JobError::BuildBudget(ErrorChain(&*error).to_string()))?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        // CREATE_NO_WINDOW: a headless runner needs no console.
        command.creation_flags(0x08000000);
    }
    command
        .current_dir(worktree)
        .arg("--scene")
        .arg(scene_file)
        .arg("--playtest")
        .arg(&route_file)
        .args(trace_state.then_some(TRACE_STATE_FLAG))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    control.record(format!("Running playtest · {}", route.display()));
    let mut child =
        spawn(&mut command).map_err(PlaytestError::io("Could not start the playtest runner"))?;
    let output = crate::job::take_pipe(child.stdout.take(), "Playtest output")?;
    let diagnostics = crate::job::take_pipe(child.stderr.take(), "Playtest log")?;
    let (status, output) = std::thread::scope(|scope| -> Result<_, PlaytestError> {
        let limit = if traced {
            TRACED_REPORT_LIMIT
        } else {
            REPORT_LIMIT
        };
        let report = scope.spawn(move || read_report(output, limit));
        let diagnostics = scope.spawn(move || read_diagnostics(diagnostics, control));
        let status = wait(&mut child, control)
            .map_err(PlaytestError::io("Could not wait for the playtest runner"))?;
        diagnostics
            .join()
            .map_err(|_| JobError::ReaderStopped("The playtest log reader"))?
            .map_err(PlaytestError::io("Could not read the playtest log"))?;
        let report = report
            .join()
            .map_err(|_| JobError::ReaderStopped("The playtest report reader"))?;
        Ok((status, report))
    })?;
    let Some(status) = status else {
        return Ok(None);
    };
    let output = output?;
    let verdict = CheckExit::from_status(status);
    ensure(verdict != CheckExit::CouldNotRun, || {
        format!(
            "The playtest runner could not run the route and exited with {status}\n{}",
            control.output()
        )
    })?;
    ensure(!output.is_empty(), || {
        format!(
            "Playtest produced no report and exited with {status}\n{}",
            control.output()
        )
    })?;
    let report: Report = serde_json::from_slice(&output)
        .map_err(PlaytestError::json("Could not decode the playtest report"))?;
    ensure(verdict == CheckExit::ran(report.goal_reached), || {
        format!(
            "The playtest runner exited with {status}, but its report says the route {}",
            if report.goal_reached {
                "passed"
            } else {
                "failed"
            }
        )
    })?;
    ensure(expects_door_event || !report.assertions.is_empty(), || {
        format!(
            "Playtest {} must report at least one assertion",
            route.display()
        )
    })?;
    let expected_event = report
        .events
        .iter()
        .find(|event| event.trigger == info.expected_trigger && event.door == info.expected_door);
    let hit_trigger = expected_event.is_some();
    let assertion_target = report
        .assertions
        .iter()
        .filter(|assertion| !assertion.passed)
        .find_map(|assertion| assertion.object.as_deref().zip(assertion.scene.as_ref()))
        .or_else(|| {
            if expects_door_event {
                return None;
            }
            report
                .assertions
                .iter()
                .find_map(|assertion| assertion.object.as_deref().zip(assertion.scene.as_ref()))
        });
    let (desired, inspect_scene) = if let Some((object, scene)) = assertion_target {
        (object, Some(scene))
    } else if hit_trigger && !report.goal_reached {
        (
            "playtest-goal",
            report.scenes.last().map(|visited| &visited.scene),
        )
    } else {
        (
            info.expected_trigger.as_str(),
            expected_event.and_then(|event| event.scene.as_ref()),
        )
    };
    let inspect_scene = inspect_scene.cloned().unwrap_or_else(|| scene.clone());
    let scene_fingerprint = if inspect_scene == scene {
        Some(report.scene_sha256.as_str())
    } else {
        report
            .scenes
            .iter()
            .rev()
            .find(|visited| visited.scene == inspect_scene)
            .map(|visited| visited.sha256.as_str())
    };
    let reviewed = if inspect_scene == scene {
        reviewed
    } else {
        SceneReview::from_git(worktree, &inspect_scene).ok()
    }
    .filter(|scene| {
        scene.working_text().is_some_and(|text| {
            scene_fingerprint.is_some_and(|expected| fingerprint(text.as_bytes()) == expected)
        })
    });
    let inspect = reviewed
        .as_ref()
        .and_then(|review| {
            review
                .after()
                .object(desired)
                .or_else(|| review.after().object(&info.expected_door))
        })
        .map_or_else(|| desired.to_owned(), |object| object.id.clone());
    let route_sha256 = read_file(&route_file)
        .ok()
        .map(|bytes| fingerprint(&bytes))
        .filter(|current| *current == original_route_sha256);
    Ok(Some(Outcome {
        reviewed,
        result: RunResult {
            route: route.to_owned(),
            scene,
            report,
            passed: verdict == CheckExit::Passed,
            expected_event: hit_trigger,
            expected_trigger: info.expected_trigger,
            expected_door: info.expected_door,
            inspect,
            inspect_scene,
            route_sha256,
        },
    }))
}

/// A run started by the CLI or an agent: the result, the job's log, and where
/// the result was saved in the editor's playtest history.
#[derive(Debug, Serialize)]
pub struct RecordedRun {
    pub passed: bool,
    pub result: RunResult,
    pub log: String,
    pub history: HistorySave,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HistorySave {
    Saved(PathBuf),
    Error(String),
}

/// Build the project's runner, play one route and save the result to the
/// editor's history in `state`, under **Build Game → Playtests → History**.
///
/// These runs have no viewport, so they save without a capture. A history
/// write failure is reported in the result, because the run itself finished.
pub fn run_and_record(
    worktree: &Path,
    state: &Path,
    route: &Path,
    release: bool,
    trace_state: bool,
    control: &JobControl,
) -> Result<RecordedRun, PlaytestError> {
    let runner = project_runner(worktree)?;
    let outcome =
        run(worktree, &runner, route, release, trace_state, control)?.ok_or_else(|| {
            PlaytestError::Invalid(format!("Playtest {} was cancelled", route.display()))
        })?;
    let result = outcome.result;
    let saved = history::write_run(
        &history::directory(state, worktree, route),
        &result,
        history::now(),
        &Err("Runs outside the editor have no viewport capture".to_owned()),
    );
    Ok(RecordedRun {
        passed: result.passed,
        result,
        log: control.output(),
        history: match saved {
            Ok(path) => HistorySave::Saved(path),
            Err(error) => HistorySave::Error(ErrorChain(&error).to_string()),
        },
    })
}

#[cfg(test)]
mod tests;

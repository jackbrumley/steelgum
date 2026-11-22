use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use gpui::Context;
use steelgum::project::{BundledRunner, resolve_project_path};

use super::{Project, ReviewWindow, Tool};

mod agent_playtest;
mod playtests;
mod process;
mod telemetry;
pub(super) use telemetry::SessionTelemetry;
pub(super) mod scene_timeline;

pub(crate) use agent_playtest::{capture_game, run_playtest};
pub(super) use playtests::Playtests;
pub(crate) use playtests::routes as playtest_routes;
use process::{build, read_diagnostics, spawn, wait};

enum Completion {
    Basic(&'static str),
    Playtest(Box<playtests::Outcome>),
}

const DOOR_MANIFEST: &str = "apps/door-game-bevy/Cargo.toml";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Job {
    Build,
    Play,
    Playtest,
}

pub(super) enum RunState {
    Idle,
    Running(Job),
    Finished(Result<&'static str, String>),
}

impl RunState {
    pub(super) fn busy(&self) -> bool {
        matches!(self, Self::Running(_))
    }

    pub(super) fn message(&self) -> Option<&str> {
        match self {
            Self::Idle => None,
            Self::Running(Job::Build) => Some("Building game…"),
            Self::Running(Job::Play) => Some("Preparing the game…"),
            Self::Running(Job::Playtest) => Some("Preparing the playtest…"),
            Self::Finished(Ok(message)) => Some(message),
            Self::Finished(Err(error)) => Some(error),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct JobControl(Arc<JobSignals>);

#[derive(Default)]
struct JobSignals {
    cancelled: AtomicBool,
    player_started: AtomicBool,
    output: Mutex<JobOutput>,
    telemetry: Mutex<SessionTelemetry>,
}

#[derive(Default)]
struct JobOutput {
    revision: u64,
    lines: VecDeque<String>,
}

impl JobControl {
    fn record(&self, line: String) {
        if let Ok(mut output) = self.0.output.lock() {
            if output.lines.len() == 100 {
                output.lines.pop_front();
            }
            output.lines.push_back(line);
            output.revision = output.revision.wrapping_add(1);
        }
    }

    pub(super) fn output(&self) -> String {
        self.0
            .output
            .lock()
            .map(|output| {
                output
                    .lines
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    }

    fn progress(&self) -> (u64, Option<String>) {
        self.0.output.lock().map_or_else(
            |_| (0, None),
            |output| (output.revision, output.lines.back().cloned()),
        )
    }

    pub(super) fn player_started(&self) -> bool {
        self.0.player_started.load(Ordering::Relaxed)
    }

    pub(super) fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }
}

enum Program {
    Cargo {
        manifest: PathBuf,
        binary: String,
        checkout_toolchain: bool,
    },
    Installed(PathBuf),
}

struct Runner {
    program: Program,
    worktree: PathBuf,
    scene: Option<PathBuf>,
}

impl Project {
    fn runner(&self, requested_scene: Option<&Path>) -> Result<Option<Runner>> {
        if let Some((root, active_scene)) = &self.source {
            let scene = requested_scene.unwrap_or(active_scene);
            let (manifest, binary, checkout_toolchain) = match &self.manifest {
                Some(project) => {
                    if let Some(BundledRunner::DoorGame) = project.bundled_runner {
                        return door_game_runner(
                            root.clone(),
                            Some(resolve_project_path(root, scene)?),
                        );
                    }
                    let Some(runner) = &project.runner else {
                        return Ok(None);
                    };
                    (
                        resolve_project_path(root, &runner.manifest)?,
                        runner.binary.clone(),
                        false,
                    )
                }
                None if root.join(DOOR_MANIFEST).is_file() => (
                    resolve_project_path(root, Path::new(DOOR_MANIFEST))?,
                    "steelgum".into(),
                    true,
                ),
                None => return Ok(None),
            };
            return Ok(Some(Runner {
                program: Program::Cargo {
                    manifest,
                    binary,
                    checkout_toolchain,
                },
                worktree: root.clone(),
                scene: Some(resolve_project_path(root, scene)?),
            }));
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let worktree = crate::packaged_player()
            .and_then(|helper| helper.parent().map(Path::to_owned))
            .unwrap_or(root);
        door_game_runner(worktree, None)
    }

    pub(super) fn can_run(&self) -> bool {
        match &self.source {
            Some((root, _)) => self.manifest.as_ref().map_or_else(
                || root.join(DOOR_MANIFEST).is_file(),
                |manifest| {
                    manifest.runner.is_some()
                        || (manifest.bundled_runner.is_some() && door_game_available())
                },
            ),
            None => door_game_available(),
        }
    }

    pub(super) fn can_build(&self) -> bool {
        if self.source.is_none()
            || self
                .manifest
                .as_ref()
                .is_some_and(|manifest| manifest.bundled_runner.is_some())
        {
            crate::packaged_player().is_none() && checkout_has_demo()
        } else {
            self.can_run()
        }
    }
}

pub(super) fn door_game_available() -> bool {
    crate::packaged_player().is_some() || checkout_has_demo()
}

fn checkout_has_demo() -> bool {
    checkout_demo_manifest().is_file()
}

fn checkout_demo_manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(DOOR_MANIFEST)
}

fn door_game_runner(worktree: PathBuf, scene: Option<PathBuf>) -> Result<Option<Runner>> {
    let program = if let Some(helper) = crate::packaged_player() {
        Program::Installed(helper)
    } else if checkout_has_demo() {
        Program::Cargo {
            manifest: checkout_demo_manifest().canonicalize()?,
            binary: "steelgum".into(),
            checkout_toolchain: true,
        }
    } else {
        return Ok(None);
    };
    Ok(Some(Runner {
        program,
        worktree,
        scene,
    }))
}

impl Runner {
    fn executable(&self, release: bool, control: &JobControl) -> Result<Option<PathBuf>> {
        match &self.program {
            Program::Cargo {
                manifest,
                binary,
                checkout_toolchain,
            } => build(manifest, binary, *checkout_toolchain, release, control),
            Program::Installed(helper) => Ok(Some(helper.clone())),
        }
    }

    fn execute(
        self,
        job: Job,
        release: bool,
        example_scene: Option<String>,
        control: JobControl,
    ) -> Result<&'static str> {
        if job == Job::Play
            && let Some(scene) = &self.scene
        {
            let relative = scene
                .strip_prefix(&self.worktree)
                .context("The starting scene must be inside the project")?;
            let linked = steelgum::scene_links::LinkedScenes::load(&self.worktree, relative)
                .context("Could not validate scene exits")?;
            if let Some(manifest) = steelgum::project::ProjectManifest::discover(&self.worktree)? {
                steelgum::gameplay_bindings::validate_gameplay_bindings(
                    &self.worktree,
                    &manifest.gameplay_bindings,
                    &linked,
                )?;
            }
        }
        let Some(executable) = self.executable(release, &control)? else {
            return Ok("Build cancelled");
        };
        if job == Job::Build {
            return Ok("Build succeeded");
        }
        if control.cancelled() {
            return Ok("Play cancelled");
        }
        let example = example_scene
            .map(|json| {
                let directory =
                    tempfile::tempdir().context("Could not prepare the example scene")?;
                std::fs::write(directory.path().join("room.json"), json)?;
                Ok::<_, anyhow::Error>(directory)
            })
            .transpose()?;
        let scene = self
            .scene
            .or_else(|| example.as_ref().map(|dir| dir.path().join("room.json")));
        let mut player = Command::new(executable);
        player
            .current_dir(self.worktree)
            .env("STEELGUM_TELEMETRY", "1")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(scene) = scene {
            use sha2::{Digest, Sha256};
            let bytes = std::fs::read(&scene)
                .with_context(|| format!("Could not read the saved scene {}", scene.display()))?;
            let fingerprint = format!("{:x}", Sha256::digest(&bytes));
            control.record(format!(
                "Requested scene · {} · {}",
                scene.display(),
                &fingerprint[..12]
            ));
            player.arg("--scene").arg(scene);
        }
        let mut child = spawn(&mut player).context("Could not start the game")?;
        control.0.player_started.store(true, Ordering::Relaxed);
        control.record("Game started".to_owned());
        let stdout = child.stdout.take().context("Game stdout unavailable")?;
        let stderr = child.stderr.take().context("Game stderr unavailable")?;
        let status = std::thread::scope(|scope| -> Result<_> {
            let output = scope.spawn(|| telemetry::read_player_diagnostics(stdout, &control));
            let diagnostics = scope.spawn(|| telemetry::read_player_diagnostics(stderr, &control));
            let status = wait(&mut child, &control)?;
            output
                .join()
                .map_err(|_| anyhow::anyhow!("Game output reader stopped"))??;
            diagnostics
                .join()
                .map_err(|_| anyhow::anyhow!("Game log reader stopped"))??;
            Ok(status)
        })?;
        match status {
            Some(status) if status.success() => Ok("Play session ended"),
            Some(status) => bail!("Game exited with {status}\n{}", control.output()),
            None => Ok("Play session stopped"),
        }
    }
}

impl ReviewWindow {
    pub(super) fn dismiss_play_failure(&mut self) {
        if self.play_panel.show_failure {
            self.play_panel.show_failure = false;
            self.viewport.set_paused(false);
        }
    }

    pub(super) fn cancel_job(&mut self, cx: &mut Context<Self>) {
        self.definitions.restart_pending = false;
        if let Some(job) = &self.job_control {
            job.cancel();
            self.job_progress = Some("Stopping…".into());
            cx.notify();
        }
    }

    pub(super) fn restart_game(&mut self, cx: &mut Context<Self>) {
        if matches!(self.run_state, RunState::Running(Job::Play)) {
            self.cancel_job(cx);
            self.definitions.restart_pending = true;
            self.job_progress = Some("Restarting with the saved scene…".into());
            cx.notify();
        }
    }

    pub(super) fn session_log(&self) -> Option<String> {
        let log = self
            .job_control
            .as_ref()
            .filter(|_| !matches!(self.run_state, RunState::Running(Job::Play)))
            .map_or_else(
                || self.definitions.last_session_log.clone(),
                JobControl::output,
            );
        (!log.is_empty()).then_some(log)
    }

    pub(super) fn run_game(&mut self, job: Job, cx: &mut Context<Self>) {
        if self.projects.closed || self.loading || self.run_state.busy() {
            return;
        }
        if job != Job::Play {
            self.dismiss_play_failure();
        }
        match self.prepare_job(job) {
            Ok(Some((runner, example))) => self.spawn_job(job, runner, example, None, cx),
            Ok(None) => {
                self.show_tool(Tool::Build);
                cx.notify();
            }
            Err(error) => {
                if job == Job::Play {
                    self.play_panel = Default::default();
                    self.play_panel.show_failure = true;
                    self.session_telemetry = Default::default();
                    self.viewport.set_paused(true);
                } else {
                    self.show_tool(Tool::Build);
                }
                self.run_state = RunState::Finished(Err(format!("{error:#}")));
                cx.notify();
            }
        }
    }

    pub(super) fn play_scene(&mut self, from_start: bool, cx: &mut Context<Self>) {
        if !self.run_state.busy() {
            self.play_from_start = from_start;
            self.run_game(Job::Play, cx);
        }
    }

    fn prepare_job(&self, job: Job) -> Result<Option<(Runner, Option<String>)>> {
        let requested_scene = (job == Job::Play && self.play_from_start)
            .then(|| self.starting_scene())
            .flatten();
        let Some(runner) = self.project.runner(requested_scene)? else {
            return Ok(None);
        };
        if job == Job::Build && matches!(runner.program, Program::Installed(_)) {
            return Ok(None);
        }
        let example = (job == Job::Play && self.project.source.is_none())
            .then(|| self.project.review.after().to_json())
            .transpose()?;
        Ok(Some((runner, example)))
    }

    fn spawn_job(
        &mut self,
        job: Job,
        runner: Runner,
        example: Option<String>,
        playtest: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if matches!(job, Job::Build | Job::Playtest) {
            self.show_tool(Tool::Build);
        }
        self.run_state = RunState::Running(job);
        if job == Job::Play {
            self.play_panel = Default::default();
            self.session_telemetry = Default::default();
            self.scene_event_marker = None;
            self.viewport.set_paused(true);
        } else {
            self.dismiss_play_failure();
            self.definitions.last_session_log.clear();
        }
        self.job_progress = None;
        let control = JobControl::default();
        self.job_control = Some(control.clone());
        let monitor = control.clone();
        cx.spawn(async move |this, cx| {
            let mut last_revision = 0;
            let mut player_started = false;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let Ok(active) = this.update(cx, |view, cx| {
                    let active = view
                        .job_control
                        .as_ref()
                        .is_some_and(|job| Arc::ptr_eq(&job.0, &monitor.0));
                    if active && !monitor.cancelled() {
                        let (revision, progress) = monitor.progress();
                        let started = monitor.player_started();
                        let telemetry_changed =
                            job == Job::Play && view.sync_session_telemetry(&monitor);
                        if revision != last_revision
                            || started != player_started
                            || telemetry_changed
                        {
                            last_revision = revision;
                            player_started = started;
                            view.job_progress = progress;
                            cx.notify();
                        }
                    }
                    active
                }) else {
                    break;
                };
                if !active {
                    break;
                }
            }
        })
        .detach();

        cx.notify();
        let release = self.release;
        let completed = control.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(route) = playtest {
                        runner
                            .execute_playtest(route, release, &control)
                            .map(|outcome| {
                                outcome.map_or(Completion::Basic("Playtest cancelled"), |outcome| {
                                    Completion::Playtest(Box::new(outcome))
                                })
                            })
                    } else {
                        runner
                            .execute(job, release, example, control)
                            .map(Completion::Basic)
                    }
                    .map_err(|error| format!("{error:#}"))
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                if job == Job::Play {
                    view.play_panel.last_log = completed.output();
                    view.play_panel.show_failure = result.is_err() && !completed.player_started();
                    view.viewport.set_paused(view.play_panel.show_failure);
                    view.sync_session_telemetry(&completed);
                } else {
                    if result.is_err() {
                        view.show_tool(Tool::Build);
                    }
                    view.definitions.last_session_log = completed.output();
                }

                view.job_control = None;
                view.job_progress = None;
                let result = match result {
                    Ok(Completion::Basic(message)) => Ok(message),
                    Ok(Completion::Playtest(outcome)) => view.apply_playtest(*outcome, cx),
                    Err(error) => Err(error),
                };
                view.run_state = RunState::Finished(result);
                if std::mem::take(&mut view.definitions.restart_pending) {
                    view.run_game(Job::Play, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Drop for ReviewWindow {
    fn drop(&mut self) {
        if let Some(job) = &self.job_control {
            job.cancel();
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn cancellation_stops_and_reaps_a_player_process() -> Result<()> {
        let mut child = spawn(Command::new("sleep").arg("30"))?;
        let control = JobControl::default();
        control.cancel();
        assert!(wait(&mut child, &control)?.is_none());
        assert!(child.try_wait()?.is_some());
        Ok(())
    }
}

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{Context, Image, ImageFormat};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use steelgum::project::resolve_project_path;
use steelgum::review::SceneReview;

use super::{Job, JobControl, ReviewWindow, RunState, Runner, read_diagnostics, spawn, wait};

const ROUTE_DIRECTORY: &str = "playtests";
const REPORT_LIMIT: u64 = 1024 * 1024;

#[derive(Default)]
pub(in crate::editor) struct Playtests {
    scanning: bool,
    routes: Vec<PathBuf>,
    issue: Option<String>,
    history: HistoryView,
    saving_observed: bool,
    observed_status: Option<Result<PathBuf, String>>,
}

#[derive(Deserialize)]
struct RouteInfo {
    scene: Option<PathBuf>,
    #[serde(default)]
    expected_trigger: String,
    #[serde(default)]
    expected_door: String,
}

#[path = "playtest_report.rs"]
mod report;
use report::Report;

#[path = "playtest_history.rs"]
pub(super) mod history;
#[path = "observed_route.rs"]
mod observed_route;
#[path = "playtest_view.rs"]
mod playtest_view;

pub(super) struct Outcome {
    // Publish a viewport capture only if it uses the exact scene tested by the runner.
    reviewed: Option<SceneReview>,
    pub(super) result: RunResult,
}

#[derive(Deserialize, Serialize)]
pub(super) struct RunResult {
    route: PathBuf,
    scene: PathBuf,
    report: Report,
    passed: bool,
    expected_event: bool,
    expected_trigger: String,
    expected_door: String,
    inspect: String,
    inspect_scene: PathBuf,
    #[serde(default)]
    route_sha256: Option<String>,
}

#[derive(Default)]
struct HistoryView {
    route: Option<PathBuf>,
    entries: Vec<history::SavedRun>,
    selected: Option<PathBuf>,
    baseline: Option<PathBuf>,
    fresh: Option<Arc<RunResult>>,
    preview: Option<Result<Arc<Image>, String>>,
    issue: Option<String>,
    pending: Option<Rc<()>>,
}

pub(crate) fn routes(root: &Path) -> Result<Vec<PathBuf>> {
    let directory = Path::new(ROUTE_DIRECTORY);
    match std::fs::symlink_metadata(root.join(directory)) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("Could not access the playtests folder"),
    }
    let directory_on_disk = resolve_project_path(root, directory)?;
    ensure!(
        directory_on_disk.is_dir(),
        "Expected playtests to be a folder"
    );
    let mut routes = Vec::new();
    for entry in std::fs::read_dir(directory_on_disk)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|ext| ext == "json")
        {
            routes.push(directory.join(entry.file_name()));
        }
    }
    routes.sort();
    Ok(routes)
}

fn read_report(output: impl std::io::Read) -> Result<Vec<u8>> {
    let mut buffer = Vec::new();
    output.take(REPORT_LIMIT + 1).read_to_end(&mut buffer)?;
    ensure!(
        buffer.len() as u64 <= REPORT_LIMIT,
        "The playtest report exceeds 1 MiB"
    );
    Ok(buffer)
}

impl Runner {
    pub(super) fn execute_playtest(
        self,
        route: PathBuf,
        release: bool,
        control: &JobControl,
    ) -> Result<Option<Outcome>> {
        let route_file = resolve_project_path(&self.worktree, &route)?;
        let route_bytes = observed_route::read(&route_file)?;
        let info: RouteInfo = serde_json::from_slice(&route_bytes)
            .with_context(|| format!("Could not read {}", route.display()))?;
        let legacy_door_route = !info.expected_trigger.is_empty();
        ensure!(
            legacy_door_route == !info.expected_door.is_empty(),
            "{} must declare both expected_trigger and expected_door together",
            route.display()
        );
        let original_route_sha256 = observed_route::fingerprint(&route_bytes);
        drop(route_bytes);
        let scene = match info.scene {
            Some(scene) => scene,
            None => Path::new("scenes").join(
                route
                    .file_name()
                    .context("Playtest route has no filename")?,
            ),
        };
        let scene_file = resolve_project_path(&self.worktree, &scene)?;
        let Some(executable) = self.executable(release, control)? else {
            return Ok(None);
        };
        if control.cancelled() {
            return Ok(None);
        }

        // The view preview is optional. The game still supplies its report when a scene
        // has a working version but Git cannot provide the reviewed version.
        let reviewed = SceneReview::from_git(&self.worktree, &scene).ok();
        let mut command = steelgum::build::playtest_command(executable.as_os_str())
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x08000000);
        }
        command
            .current_dir(&self.worktree)
            .arg("--scene")
            .arg(scene_file)
            .arg("--playtest")
            .arg(&route_file)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        control.record(format!("Running playtest · {}", route.display()));
        let mut child = spawn(&mut command).context("Could not start the playtest runner")?;
        let output = child.stdout.take().context("Playtest output unavailable")?;
        let diagnostics = child.stderr.take().context("Playtest log unavailable")?;
        let (status, output) = std::thread::scope(|scope| -> Result<_> {
            let report = scope.spawn(move || read_report(output));
            let diagnostics = scope.spawn(move || read_diagnostics(diagnostics, control));
            let status = wait(&mut child, control)?;
            diagnostics
                .join()
                .map_err(|_| anyhow::anyhow!("Playtest log reader stopped"))??;
            let report = report
                .join()
                .map_err(|_| anyhow::anyhow!("Playtest report reader stopped"))?;
            Ok((status, report))
        })?;
        let Some(status) = status else {
            return Ok(None);
        };
        let output = output?;
        if output.is_empty() {
            bail!(
                "Playtest produced no report and exited with {status}\n{}",
                control.output()
            );
        }
        let report: Report =
            serde_json::from_slice(&output).context("Could not decode the playtest report")?;
        ensure!(
            legacy_door_route || !report.assertions.is_empty(),
            "Playtest {} must report at least one assertion",
            route.display()
        );
        let expected_event = report.events.iter().find(|event| {
            event.trigger == info.expected_trigger && event.door == info.expected_door
        });
        let hit_trigger = expected_event.is_some();
        let assertion_target = report
            .assertions
            .iter()
            .filter(|assertion| !assertion.passed)
            .find_map(|assertion| assertion.object.as_deref().zip(assertion.scene.as_ref()))
            .or_else(|| {
                if legacy_door_route {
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
        let fingerprint = if inspect_scene == scene {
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
            SceneReview::from_git(&self.worktree, &inspect_scene).ok()
        }
        .filter(|scene| {
            scene.working_text().is_some_and(|text| {
                fingerprint.is_some_and(|fingerprint| {
                    format!("{:x}", Sha256::digest(text.as_bytes())) == fingerprint
                })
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
        let route_sha256 = observed_route::read(&route_file)
            .ok()
            .map(|bytes| observed_route::fingerprint(&bytes))
            .filter(|current| *current == original_route_sha256);
        Ok(Some(Outcome {
            reviewed,
            result: RunResult {
                route,
                scene,
                report,
                passed: status.success(),
                expected_event: hit_trigger,
                expected_trigger: info.expected_trigger,
                expected_door: info.expected_door,
                inspect,
                inspect_scene,
                route_sha256,
            },
        }))
    }
}

impl ReviewWindow {
    pub(in crate::editor) fn refresh_playtests(&mut self, cx: &mut Context<Self>) {
        let Some((root, _)) = self.project.source.as_ref() else {
            return;
        };
        if self.definitions.playtests.scanning || !self.has_playtest_runner() {
            return;
        }
        let root = root.clone();
        self.definitions.playtests.scanning = true;
        cx.spawn(async move |entity, cx| {
            let source = root.clone();
            let result = cx
                .background_executor()
                .spawn(async move { routes(&source) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if view
                    .project
                    .source
                    .as_ref()
                    .is_none_or(|(source, _)| *source != root)
                {
                    return;
                }
                let tests = &mut view.definitions.playtests;
                tests.scanning = false;
                match result {
                    Ok(routes) => {
                        tests.routes = routes;
                        tests.issue = None;
                        if tests.history.route.is_none()
                            && let Some(route) = tests.routes.first().cloned()
                        {
                            view.open_playtest_history(route, cx);
                        }
                    }
                    Err(error) => {
                        tests.issue = Some(format!("{error:#}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn has_playtest_runner(&self) -> bool {
        self.project
            .manifest
            .as_ref()
            .is_some_and(|manifest| manifest.runner.is_some())
    }

    fn run_playtest(&mut self, route: PathBuf, cx: &mut Context<Self>) {
        if self.project_busy() || !self.has_playtest_runner() {
            return;
        }
        self.dismiss_play_failure();
        self.open_playtest_history(route.clone(), cx);
        match self.project.runner(None) {
            Ok(Some(runner)) => self.spawn_job(Job::Playtest, runner, None, Some(route), cx),
            Ok(None) => {
                self.run_state = RunState::Finished(Err(
                    "This project does not declare a playtest runner".to_owned(),
                ))
            }
            Err(error) => self.run_state = RunState::Finished(Err(format!("{error:#}"))),
        }
        cx.notify();
    }

    pub(super) fn apply_playtest(
        &mut self,
        outcome: Outcome,
        cx: &mut Context<Self>,
    ) -> Result<&'static str, String> {
        let Outcome { reviewed, result } = outcome;
        let summary = if result.passed {
            Ok("Playtest passed")
        } else {
            Err("Playtest failed".to_owned())
        };
        let route = result.route.clone();
        let result = Arc::new(result);
        let capture = reviewed
            .context("The tested scene revision is unavailable")
            .and_then(|review| {
                let selection = review
                    .after()
                    .object(&result.inspect)
                    .map(|_| result.inspect.clone());
                let mut view = self.viewport_view();
                view.render_scene = view
                    .rendering
                    .as_ref()
                    .and_then(|rendering| rendering.scene_index(&result.inspect_scene));
                view.environment = view.rendering.as_ref().and_then(|rendering| {
                    let cycle = rendering.scene(&result.inspect_scene)?.day_cycle.as_ref()?;
                    Some(cycle.lighting(cycle.start_hour, rendering.environment))
                });
                view.review = Arc::new(review);
                view.before = false;
                view.focus = selection.is_some();
                view.selection = selection;
                view.edit_mode = None;
                view.preview = None;
                view.active_handle = None;
                view.event_position = None;
                self.viewport.capture_framed(&view)
            });
        let tests = &mut self.definitions.playtests;
        if tests.history.route.as_ref() == Some(&route) {
            tests.history.fresh = Some(result.clone());
            tests.history.selected = None;
            tests.history.preview = None;
        }

        let Some((root, _)) = self.project.source.as_ref() else {
            return summary;
        };
        let root = root.clone();
        let directory = crate::editor::state_directory()
            .map(|state| history::directory(&state, &root, &route))
            .context("The playtest state folder is unavailable");
        let finished_at = chrono::Utc::now().timestamp_millis();
        cx.spawn(async move |entity, cx| {
            let recording = result.clone();
            let (saved, preview) = cx
                .background_executor()
                .spawn(async move {
                    let png = capture
                        .and_then(|capture| capture())
                        .map_err(|error| format!("{error:#}"));
                    let saved = directory.and_then(|directory| {
                        history::write_run(&directory, &recording, finished_at, &png)
                    });
                    let preview = saved.is_err().then_some(png);
                    (saved, preview)
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if !view.watching_playtest_route(&root, &route) {
                    return;
                }
                match saved {
                    Ok(path) => view.reload_playtest_history(&route, Some((path, result)), cx),
                    Err(error) => {
                        let history = &mut view.definitions.playtests.history;
                        if history
                            .fresh
                            .as_ref()
                            .is_some_and(|fresh| Arc::ptr_eq(fresh, &result))
                        {
                            history.issue =
                                Some(format!("Could not save the playtest · {error:#}"));
                            history.preview = preview.map(|preview| {
                                preview
                                    .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)))
                            });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        summary
    }

    fn watching_playtest_route(&self, root: &Path, route: &Path) -> bool {
        self.project
            .source
            .as_ref()
            .is_some_and(|(source, _)| source == root)
            && self.definitions.playtests.history.route.as_deref() == Some(route)
    }

    fn open_playtest_history(&mut self, route: PathBuf, cx: &mut Context<Self>) {
        if self.definitions.playtests.history.route.as_ref() != Some(&route) {
            self.definitions.playtests.history = HistoryView {
                route: Some(route.clone()),
                ..HistoryView::default()
            };
        }
        self.reload_playtest_history(&route, None, cx);
    }

    fn reload_playtest_history(
        &mut self,
        route: &Path,
        saved: Option<(PathBuf, Arc<RunResult>)>,
        cx: &mut Context<Self>,
    ) {
        let Some((root, _)) = self.project.source.as_ref() else {
            return;
        };
        let root = root.clone();
        let route = route.to_owned();
        let Some(directory) =
            crate::editor::state_directory().map(|state| history::directory(&state, &root, &route))
        else {
            self.definitions.playtests.history.issue =
                Some("The playtest state folder is unavailable".to_owned());
            cx.notify();
            return;
        };
        let token = Rc::new(());
        let history = &mut self.definitions.playtests.history;
        history.pending = Some(token.clone());
        if history.fresh.is_none() {
            history.issue = None;
        }
        cx.spawn(async move |entity, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { history::read_runs(&directory) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if !view.watching_playtest_route(&root, &route) {
                    return;
                }
                let history = &mut view.definitions.playtests.history;
                if history
                    .pending
                    .as_ref()
                    .is_none_or(|active| !Rc::ptr_eq(active, &token))
                {
                    return;
                }
                history.pending = None;
                match result {
                    Ok(entries) => {
                        if history
                            .baseline
                            .as_ref()
                            .is_some_and(|path| !entries.iter().any(|run| &run.path == path))
                        {
                            history.baseline = None;
                        }
                        let current_saved = saved.as_ref().filter(|(_, finished)| {
                            history
                                .fresh
                                .as_ref()
                                .is_some_and(|fresh| Arc::ptr_eq(fresh, finished))
                        });
                        let selected = history
                            .selected
                            .as_ref()
                            .or_else(|| current_saved.map(|(path, _)| path))
                            .filter(|path| entries.iter().any(|run| &run.path == *path))
                            .cloned()
                            .or_else(|| entries.first().map(|entry| entry.path.clone()));
                        history.entries = entries;
                        // An older write can finish after a later run. Keep the later run visible.
                        if history.fresh.is_none() || current_saved.is_some() {
                            history.fresh = None;
                            if let Some(path) = selected {
                                view.select_playtest_run(path, cx);
                            } else {
                                history.selected = None;
                                history.preview = None;
                            }
                        }
                    }
                    Err(error) => {
                        history.issue = Some(format!("Could not load playtest history · {error:#}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_playtest_run(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let history = &mut self.definitions.playtests.history;
        let Some(entry) = history.entries.iter().find(|entry| entry.path == path) else {
            return;
        };
        let has_capture = matches!(&entry.record.capture, history::Capture::Saved { .. });
        history.fresh = None;
        history.selected = Some(path.clone());
        history.preview = None;
        if has_capture {
            cx.spawn(async move |entity, cx| {
                let source = path.clone();
                let preview = cx
                    .background_executor()
                    .spawn(async move { history::read_capture(&source) })
                    .await;
                let _ = entity.update(cx, |view, cx| {
                    let history = &mut view.definitions.playtests.history;
                    if history.selected.as_ref() == Some(&path) {
                        history.preview = Some(
                            preview
                                .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)))
                                .map_err(|error| format!("{error:#}")),
                        );
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "playtest_tests.rs"]
mod tests;

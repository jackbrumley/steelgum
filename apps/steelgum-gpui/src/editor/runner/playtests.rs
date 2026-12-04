use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Context as _;
use gpui::{Context, Image, ImageFormat};
use steelgum::playtest::{Outcome, RunResult, history, routes};

use super::{Job, ReviewWindow, RunState};
use steelgum::error_chain::ErrorChain;

#[derive(Default)]
pub(in crate::editor) struct Playtests {
    scanning: bool,
    routes: Vec<PathBuf>,
    issue: Option<String>,
    history: HistoryView,
    saving_observed: bool,
    observed_status: Option<Result<PathBuf, String>>,
}

#[path = "observed_route.rs"]
mod observed_route;
#[path = "playtest_view.rs"]
mod playtest_view;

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
                        tests.issue = Some(ErrorChain(&error).to_string());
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

    pub(in crate::editor) fn can_run_playtests(&self) -> bool {
        self.has_playtest_runner() && !self.project_busy()
    }

    /// Run a route the Build pane lists, as `playtest.run` does.
    pub(in crate::editor) fn run_playtest_route(
        &mut self,
        route: &str,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let tests = &self.definitions.playtests;
        let Some(route) = tests
            .routes
            .iter()
            .find(|known| known.as_path() == Path::new(route))
        else {
            anyhow::ensure!(
                !tests.scanning,
                "Steelgum is still scanning playtests/. Retry in a moment."
            );
            anyhow::ensure!(
                !tests.routes.is_empty(),
                "No playtest routes are listed. Run panel.build to scan playtests/, then retry."
            );
            anyhow::bail!(
                "Unknown playtest route {route}. Known routes: {}",
                tests
                    .routes
                    .iter()
                    .map(|route| route.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        };
        self.run_playtest(route.clone(), cx);
        Ok(())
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
            Err(error) => {
                self.run_state = RunState::Finished(Err(ErrorChain(error.as_ref()).to_string()))
            }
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
            tests.history.fresh = Some(Arc::clone(&result));
            tests.history.selected = None;
            tests.history.preview = None;
        }

        let Some((root, _)) = self.project.source.as_ref() else {
            return summary;
        };
        let root = root.clone();
        let directory = crate::user_dirs::state()
            .map(|state| history::directory(&state, &root, &route))
            .context("The playtest state folder is unavailable");
        let finished_at = history::now();
        cx.spawn(async move |entity, cx| {
            let recording = Arc::clone(&result);
            let (saved, preview) = cx
                .background_executor()
                .spawn(async move {
                    let png = capture
                        .and_then(|capture| capture())
                        .map_err(|error| ErrorChain(error.as_ref()).to_string());
                    let saved = directory.and_then(|directory| {
                        Ok(history::write_run(
                            &directory,
                            &recording,
                            finished_at,
                            &png,
                        )?)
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
                            history.issue = Some(format!(
                                "Could not save the playtest · {}",
                                ErrorChain(error.as_ref())
                            ));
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
            crate::user_dirs::state().map(|state| history::directory(&state, &root, &route))
        else {
            self.definitions.playtests.history.issue =
                Some("The playtest state folder is unavailable".to_owned());
            cx.notify();
            return;
        };
        let token = Rc::new(());
        let history = &mut self.definitions.playtests.history;
        history.pending = Some(Rc::clone(&token));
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
                        history.issue = Some(format!(
                            "Could not load playtest history · {}",
                            ErrorChain(&error)
                        ))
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
                                .map_err(|error| ErrorChain(&error).to_string()),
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

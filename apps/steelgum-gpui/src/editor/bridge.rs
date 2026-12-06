mod settle;

use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AppContext as _, BackgroundExecutor, Context, Task, Window};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use steelgum::review::{ObjectChange, ObjectChanges};
use steelgum::scene_edit::SceneEditReceipt;
use steelgum::scene_ops::{SceneOp, apply_scene_ops};

use crate::live_bridge::window_project::{self, ShownProject};
use crate::live_bridge::{
    EDITOR_POLL_INTERVAL, Incoming, Query, Request, Revision, Session, scene_ops_reply,
    take_requests,
};
use crate::viewport::PendingScreenshot;

use super::{Job, ReviewWindow, RunState};
use settle::settle_live_views;
use steelgum_platform::error_chain::ErrorChain;

enum Reply {
    Json(Value),
    Edit(Task<Result<Value>>),
    Screenshot(PendingScreenshot, Value),
}

/// Captures that read the drawn viewport, which lags a command by a frame or more.
fn shows_viewport(query: &Query) -> bool {
    matches!(
        query,
        Query::Capture {
            object_id: None,
            ..
        } | Query::CaptureWindow { .. }
    )
}

impl ReviewWindow {
    pub(crate) fn start_agent_bridge(&mut self, cx: &mut Context<Self>) {
        let result = crate::user_dirs::state()
            .context("No Steelgum state directory is available")
            .and_then(|path| Session::start(&path));
        match result {
            Ok(session) => self.serve_agent_bridge(session, cx),
            Err(error) => steelgum_platform::log::error(format_args!(
                "Could not start the Steelgum live agent bridge: {}",
                ErrorChain(error.as_ref())
            )),
        }
    }

    fn serve_agent_bridge(&mut self, session: Session, cx: &mut Context<Self>) {
        let path = session.path().to_owned();
        let task = cx.spawn(async move |window, cx| {
            let background = cx.background_executor().clone();
            loop {
                background.timer(EDITOR_POLL_INTERVAL).await;
                let request_path = path.clone();
                let requests = match background
                    .spawn(async move { take_requests(&request_path) })
                    .await
                {
                    Ok(requests) => requests,
                    Err(error) => {
                        steelgum_platform::log::error(format_args!(
                            "Could not read Steelgum live requests: {}",
                            ErrorChain(error.as_ref())
                        ));
                        break;
                    }
                };
                for incoming in requests {
                    let request = &incoming.request;
                    // Capture what a command just changed, not the frame before it.
                    if shows_viewport(&request.query) {
                        let Some(settled) = settle_live_views(&window, cx, &background).await
                        else {
                            return;
                        };
                        if let Err(error) = settled {
                            answer(incoming, Err(error), &background).await;
                            continue;
                        }
                    }
                    let Ok(handle) = window.read_with(cx, |view, _| view.window_handle) else {
                        return;
                    };
                    // Commands and window captures need the native window as well.
                    let reply = match handle {
                        Some(handle) => cx
                            .update_window(handle, |_, native, cx| {
                                window.update(cx, |view, cx| {
                                    view.agent_reply(request, Some(native), cx)
                                })
                            })
                            .and_then(|reply| reply),
                        None => window.update(cx, |view, cx| view.agent_reply(request, None, cx)),
                    };
                    let Ok(reply) = reply else {
                        return;
                    };
                    let result = match reply {
                        Ok(Reply::Edit(task)) => task.await,
                        Ok(Reply::Json(value)) => Ok(value),
                        Ok(Reply::Screenshot(capture, metadata)) => {
                            background
                                .spawn(async move { finish_screenshot(capture, metadata) })
                                .await
                        }
                        Err(error) => Err(error),
                    };
                    answer(incoming, result, &background).await;
                }
            }
        });
        self.agent_bridge = Some(session.attach(task));
    }

    fn agent_reply(
        &mut self,
        request: &Request,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Result<Reply> {
        // Checked in the same step that handles the query, so the open
        // project cannot change in between.
        let shown = self.shown_project();
        if let Some(problem) = window_project::refusal(request, &shown) {
            bail!(problem);
        }
        let query = &request.query;
        ensure!(
            !self.projects.closed
                || matches!(
                    query,
                    Query::Status
                        | Query::ListCommands
                        | Query::RunCommand { .. }
                        | Query::CaptureWindow { .. }
                ),
            "Open a project first."
        );
        match query {
            Query::Status => Ok(Reply::Json(window_project::annotate(
                self.agent_status(),
                request,
                &shown,
            ))),
            Query::ListCommands => Ok(Reply::Json(window_project::annotate(
                self.agent_commands(),
                request,
                &shown,
            ))),
            Query::RunCommand { id, arguments } => self
                .agent_run_command(id, arguments, window, cx)
                .map(Reply::Json),
            Query::CaptureWindow { panel } => {
                let (capture, metadata) = self.agent_capture_window(*panel, window, cx)?;
                Ok(Reply::Screenshot(capture, metadata))
            }
            Query::ListObjects => Ok(Reply::Json(self.agent_objects())),
            Query::EditScene {
                worktree,
                scene,
                expected_sha256,
                ops,
            } => self.agent_edit(worktree, scene, expected_sha256, ops, cx),
            Query::Capture {
                object_id,
                revision,
            } => self.agent_capture(object_id.as_deref(), *revision),
        }
    }

    /// Apply an agent's scene batch with an Undo entry when this window shows the scene.
    fn agent_edit(
        &mut self,
        worktree: &Path,
        scene: &Path,
        expected_sha256: &str,
        ops: &Value,
        cx: &mut Context<Self>,
    ) -> Result<Reply> {
        let showing = self.project.source.as_ref().is_some_and(|(root, path)| {
            path == scene && root.canonicalize().is_ok_and(|root| root == worktree)
        });
        if !showing {
            return Ok(Reply::Json(json!({"applied": false})));
        }
        ensure!(
            !self.project_busy() && !self.definitions.has_unsaved_draft(),
            "Steelgum is busy or has an unsaved draft. Finish it in the window, then retry."
        );
        let ops: Vec<SceneOp> = serde_json::from_value(ops.clone())?;
        let expected = self
            .project
            .review
            .working_text()
            .context("No writable scene is open.")?;
        ensure!(
            scene_sha256(expected) == expected_sha256,
            "{} changed since it was read. Read the scene again and retry with its working_sha256.",
            scene.display()
        );
        let (worktree, scene, expected) =
            (worktree.to_owned(), scene.to_owned(), expected.to_owned());
        self.definitions.writing = true;
        cx.notify();
        Ok(Reply::Edit(cx.spawn(async move |view, cx| {
            let path = scene.clone();
            let result = cx
                .background_executor()
                .spawn(async move { apply_scene_ops(&worktree, &path, &expected, &ops) })
                .await;
            view.update(cx, |view, cx| {
                view.definitions.writing = false;
                cx.notify();
                let receipt = result?;
                let data = scene_ops_reply(&scene, &receipt, true)?;
                view.record_scene_edit(
                    SceneEditReceipt {
                        before: receipt.before,
                        after: receipt.after,
                        // A batch that selects nothing, such as a deletion,
                        // is named by its scene in the history.
                        object_id: receipt
                            .select
                            .unwrap_or_else(|| scene.display().to_string()),
                    },
                    "agent edit",
                );
                view.refresh(cx);
                Ok::<_, anyhow::Error>(data)
            })?
        })))
    }

    pub(super) fn job_phase(&self) -> &'static str {
        match self.run_state {
            RunState::Idle => "idle",
            RunState::Running(Job::Build) => "building",
            RunState::Running(Job::Play) => "playing",
            RunState::Running(Job::Playtest) => "playtesting",
            RunState::Finished(Ok(_)) => "finished",
            RunState::Finished(Err(_)) => "failed",
        }
    }

    fn agent_status(&self) -> Value {
        json!({
            "protocol": crate::live_bridge::WINDOW_PROTOCOL,
            "steelgum_version": env!("CARGO_PKG_VERSION"),
            "project": self.agent_project(self.before),
            "manifest_runner": self.project.manifest.as_ref().and_then(|manifest| manifest.runner.as_ref()),
            "can_build": !self.projects.closed && self.project.can_build(),
            "can_play": !self.projects.closed && self.project.can_run(),
            "selected_object": self.selected,
            "viewport": { "projection": if self.top_down { "2d" } else { "3d" }, "focused": self.focus },
            "opening_project": self.loading,
            "project_error": self.status,
            "scene_error": self.live_issue,
            "setup": self.agent_setup(),
            "job": {
                "phase": self.job_phase(),
                "message": self.run_state.message(),
                "progress": self.job_progress,
                "recent_log": self.session_log(),
            },
        })
    }

    fn agent_objects(&self) -> Value {
        json!({
            "project": self.agent_project(self.before),
            "selected_object": self.selected,
            "working_sha256": self.project.review.working_text().map(scene_sha256),
            "objects": self.scene_revision().objects(),
            "changes": self.project.review.changes().iter().map(agent_change).collect::<Vec<_>>(),
        })
    }

    fn agent_capture(&self, object_id: Option<&str>, revision: Option<Revision>) -> Result<Reply> {
        let mut view = self.viewport_view();
        if let Some(id) = object_id {
            view.before = revision.map_or(view.before, |revision| revision == Revision::Before);
            ensure!(
                view.scene().object(id).is_some(),
                "Object {id} is absent from the {} scene.",
                revision_label(view.before)
            );
            view.selection = Some(id.to_owned());
            view.focus = true;
        } else if revision.is_some() {
            bail!("Choose an object ID to capture a particular revision.");
        }
        let scene = view.scene().to_json()?;
        let project = self.agent_project(view.before);
        let framed = object_id.is_some();
        let capture = if framed {
            self.viewport.capture_framed(&view)?
        } else {
            self.viewport.capture(&view)?
        };
        let camera = self.viewport.capture_camera(&view, framed);
        Ok(Reply::Screenshot(
            capture,
            json!({
                "project": project,
                "scene_sha256": format!("{:x}", Sha256::digest(scene.as_bytes())),
                "object_id": view.selection,
                "framed_object": framed,
                "projection": if view.top_down { "2d" } else { "3d" },
                "camera": camera,
            }),
        ))
    }

    /// The project this window shows, to compare with a request's expected project.
    fn shown_project(&self) -> ShownProject {
        if self.projects.closed {
            return ShownProject::Nothing;
        }
        match &self.project.source {
            Some((root, _)) => ShownProject::folder(root),
            None => ShownProject::Example,
        }
    }

    pub(super) fn agent_project(&self, before: bool) -> Value {
        if self.projects.closed {
            return Value::Null;
        }
        let (worktree, scene) = self.project.source.as_ref().map_or_else(
            || (None, PathBuf::from("examples/door-game/scenes/room.json")),
            |(worktree, scene)| (Some(worktree.as_path()), scene.clone()),
        );
        json!({
            "name": self.project.name,
            "worktree": worktree,
            "scene": scene,
            "revision": revision_label(before),
            "git_base": self.project.review.base_revision(),
        })
    }
}

/// Write a live request's reply, logging a reply that cannot be written.
async fn answer(incoming: Incoming, result: Result<Value>, background: &BackgroundExecutor) {
    let answered = background
        .spawn(async move {
            incoming.respond(result.map_err(|error| ErrorChain(error.as_ref()).to_string()))
        })
        .await;
    if let Err(error) = answered {
        steelgum_platform::log::error(format_args!(
            "Could not answer a Steelgum live request: {}",
            ErrorChain(error.as_ref())
        ));
    }
}

pub(crate) fn scene_sha256(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn finish_screenshot(capture: PendingScreenshot, mut metadata: Value) -> Result<Value> {
    let bytes = capture()?;
    let mut file = tempfile::Builder::new()
        .prefix("steelgum-live-")
        .suffix(".png")
        .tempfile()?;
    file.write_all(&bytes)?;
    let (_, path) = file.keep()?;
    metadata["png_path"] = json!(path);
    Ok(metadata)
}

fn revision_label(before: bool) -> &'static str {
    if before { "before" } else { "after" }
}

fn agent_change(change: &ObjectChange) -> Value {
    match change.changes {
        ObjectChanges::Added => json!({"id": change.id, "kind": "added"}),
        ObjectChanges::Removed => json!({"id": change.id, "kind": "removed"}),
        ObjectChanges::Modified {
            name,
            center,
            size,
            color,
            blocks,
            behavior,
        } => {
            let fields = [
                (name, "name"),
                (center, "center"),
                (size, "size"),
                (color, "color"),
                (blocks, "blocks"),
                (behavior, "behavior"),
            ]
            .into_iter()
            .filter_map(|(changed, field)| changed.then_some(field))
            .collect::<Vec<_>>();
            json!({"id": change.id, "kind": "modified", "fields": fields})
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

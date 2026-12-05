use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AppContext as _, Context, Task, Window};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use steelgum::review::{ObjectChange, ObjectChanges};
use steelgum::scene_edit::SceneEditReceipt;
use steelgum::scene_ops::{SceneOp, apply_scene_ops};

use crate::live_bridge::{
    EDITOR_POLL_INTERVAL, Query, Revision, Session, scene_ops_reply, take_requests,
};
use crate::viewport::PendingScreenshot;

use super::{Job, ReviewWindow, RunState};
use steelgum::error_chain::ErrorChain;

enum Reply {
    Json(Value),
    Edit(Task<Result<Value>>),
    Screenshot(PendingScreenshot, Value),
}

/// How long a capture waits for the viewport to draw the current camera.
const VIEWPORT_SETTLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);
const VIEWPORT_SETTLE_POLL: std::time::Duration = std::time::Duration::from_millis(16);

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
    /// Whether the scene viewport, and the Asset Studio's view when it is
    /// open, show what the last command asked for.
    fn live_views_settled(&self) -> bool {
        self.viewport.settled(&self.viewport_view())
            && (!self.asset_studio_visible() || self.studio.settled(self.settings.viewport.quality))
    }

    pub(crate) fn start_agent_bridge(&mut self, cx: &mut Context<Self>) {
        let result = crate::user_dirs::state()
            .context("No Steelgum state directory is available")
            .and_then(|path| Session::start(&path));
        match result {
            Ok(session) => self.serve_agent_bridge(session, cx),
            Err(error) => steelgum::log::error(format_args!(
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
                        steelgum::log::error(format_args!(
                            "Could not read Steelgum live requests: {}",
                            ErrorChain(error.as_ref())
                        ));
                        break;
                    }
                };
                for incoming in requests {
                    let query = &incoming.query;
                    if shows_viewport(query) {
                        // Capture what a command just changed, not the frame before it.
                        let started = std::time::Instant::now();
                        while started.elapsed() < VIEWPORT_SETTLE_TIMEOUT {
                            let Ok(settled) =
                                window.read_with(cx, |view, _| view.live_views_settled())
                            else {
                                return;
                            };
                            if settled {
                                break;
                            }
                            background.timer(VIEWPORT_SETTLE_POLL).await;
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
                                    view.agent_reply(query, Some(native), cx)
                                })
                            })
                            .and_then(|reply| reply),
                        None => window.update(cx, |view, cx| view.agent_reply(query, None, cx)),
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
                    let answered = background
                        .spawn(async move {
                            incoming.respond(
                                result.map_err(|error| ErrorChain(error.as_ref()).to_string()),
                            )
                        })
                        .await;
                    if let Err(error) = answered {
                        steelgum::log::error(format_args!(
                            "Could not answer a Steelgum live request: {}",
                            ErrorChain(error.as_ref())
                        ));
                    }
                }
            }
        });
        self.agent_bridge = Some(session.attach(task));
    }

    fn agent_reply(
        &mut self,
        query: &Query,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Result<Reply> {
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
            Query::Status => Ok(Reply::Json(self.agent_status())),
            Query::ListCommands => Ok(Reply::Json(self.agent_commands())),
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
            solid,
            behavior,
        } => {
            let fields = [
                (name, "name"),
                (center, "center"),
                (size, "size"),
                (color, "color"),
                (solid, "solid"),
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
mod tests {
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    use gpui::{AppContext, HeadlessAppContext};
    use gpui_wgpu::CosmicTextSystem;

    use super::*;
    use crate::editor::Project;

    #[test]
    fn live_edit_writes_the_shown_scene_and_rejects_a_stale_revision() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let project = super::super::starter::create(directory.path().to_owned(), "Live Move")?;
        let worktree = project.repo.clone();
        let scene = project.path.clone();
        let expected_sha256 = scene_sha256(project.review.working_text().unwrap());
        let edit_plate = |scene: &Path| Query::EditScene {
            worktree: worktree.canonicalize().unwrap(),
            scene: scene.to_owned(),
            expected_sha256: expected_sha256.clone(),
            ops: json!([{"op": "set_object", "id": "plate", "center": [2, 0, 1]}]),
        };
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let session = Session::start(directory.path())?;
        let _window = app.new(|cx| {
            let mut window = ReviewWindow::new(project.into_project(), cx);
            window.serve_agent_bridge(session, cx);
            window
        });
        app.run_until_parked();
        let elsewhere = call_live(
            &mut app,
            directory.path(),
            edit_plate(Path::new("other.json")),
        )?;
        assert_eq!(elsewhere["applied"], false);
        let moved = call_live(&mut app, directory.path(), edit_plate(&scene))?;
        assert_eq!(moved["applied"], true);
        assert_eq!(moved["changed"], json!(["plate"]));
        assert_eq!(moved["objects"][0]["center"], json!([2., 0., 1.]));
        let text = std::fs::read_to_string(worktree.join(&scene))?;
        assert_eq!(moved["working_sha256"], scene_sha256(&text));
        assert_eq!(
            steelgum::Scene::from_json(&text)?
                .object("plate")
                .unwrap()
                .center,
            [2., 0., 1.]
        );
        let error = call_live(&mut app, directory.path(), edit_plate(&scene)).unwrap_err();
        let issue = error.to_string();
        assert!(
            issue.contains("changed") || issue.contains("stale"),
            "{issue}"
        );
        assert_eq!(std::fs::read_to_string(worktree.join(scene))?, text);
        Ok(())
    }

    fn call_live(
        app: &mut HeadlessAppContext,
        directory: &std::path::Path,
        query: Query,
    ) -> Result<Value> {
        thread::scope(|scope| -> Result<Value> {
            let client = scope.spawn(|| crate::live_bridge::query_at(directory, query));
            // Drive the window until the client ends. The client bounds its own
            // wait by the window's progress and names the stalled step, so a
            // wall-clock deadline here would only fail a slow, loaded machine.
            while !client.is_finished() {
                app.advance_clock(EDITOR_POLL_INTERVAL);
                app.run_until_parked();
                thread::sleep(Duration::from_millis(10));
            }
            client.join().unwrap()
        })
    }

    #[test]
    fn live_commands_run_through_the_registry_and_report_the_window() -> Result<()> {
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let project = Project::demo(crate::demo()?);
        let directory = tempfile::tempdir()?;
        let session = Session::start(directory.path())?;
        let _window = app.new(|cx| {
            let mut window = ReviewWindow::new(project, cx);
            window.serve_agent_bridge(session, cx);
            window
        });
        app.run_until_parked();
        let run = |app: &mut HeadlessAppContext, id: &str, arguments: Value| {
            call_live(
                app,
                directory.path(),
                Query::RunCommand {
                    id: id.to_owned(),
                    arguments: serde_json::from_value(arguments).unwrap(),
                },
            )
        };
        let listed = call_live(&mut app, directory.path(), Query::ListCommands)?;
        let enabled = |id: &str| {
            listed["commands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|command| command["id"] == id)
                .map(|command| command["enabled"].clone())
        };
        assert_eq!(enabled("panel.objects"), Some(json!(true)));
        assert_eq!(enabled("history.undo"), Some(json!(false)));
        assert_eq!(enabled("game.stop"), Some(json!(false)));

        let opened = run(&mut app, "panel.objects", json!({}))?;
        assert_eq!(opened["state"]["tool_menu"]["section"], "Objects");
        let selected = run(&mut app, "object.select", json!({"object_id": "door"}))?;
        assert_eq!(selected["state"]["selected_object"], "door");
        assert_eq!(selected["state"]["properties"], "Objects");
        let focused = run(&mut app, "viewport.focus_object", json!({}))?;
        assert_eq!(focused["state"]["viewport"]["focused"], true);
        let settings = run(&mut app, "settings.agent_access", json!({}))?;
        assert_eq!(settings["state"]["properties"], "Agent Access");

        for (id, arguments, issue) in [
            ("history.undo", json!({}), "unavailable"),
            (
                "object.select",
                json!({"object_id": "ghost"}),
                "No object or group ghost",
            ),
            ("object.select", json!({}), "needs the argument object_id"),
            (
                "workspace.find_tool",
                json!({}),
                "needs the open editor window",
            ),
            ("panel.nowhere", json!({}), "Unknown editor command"),
        ] {
            let error = run(&mut app, id, arguments).unwrap_err().to_string();
            assert!(error.contains(issue), "{id}: {error}");
        }
        let capture = call_live(
            &mut app,
            directory.path(),
            Query::CaptureWindow { panel: None },
        );
        assert!(
            capture
                .unwrap_err()
                .to_string()
                .contains("open editor window")
        );
        Ok(())
    }

    #[test]
    fn live_status_and_objects_describe_the_open_window() -> Result<()> {
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let project = Project::demo(crate::demo()?);
        let directory = tempfile::tempdir()?;
        let session = Session::start(directory.path())?;
        let window = app.new(|cx| {
            let mut window = ReviewWindow::new(project, cx);
            window.serve_agent_bridge(session, cx);
            window
        });
        app.run_until_parked();
        app.update(|cx| {
            window.update(cx, |window, _| {
                window.before = true;
                window.live_issue = Some("Invalid scene save".to_owned());
                window.run_state = RunState::Finished(Err("Could not build".to_owned()));
                let data = window.agent_objects();
                assert!(
                    data["changes"].as_array().unwrap().iter().any(|item| {
                        item["id"] == "plate" && item["fields"] == json!(["color"])
                    })
                );
            });
        });
        let status = call_live(&mut app, directory.path(), Query::Status)?;
        assert_eq!(status["project"]["revision"], "before");
        assert_eq!(status["scene_error"], "Invalid scene save");
        assert_eq!(status["job"]["message"], "Could not build");
        assert_eq!(status["selected_object"], "plate");
        Ok(())
    }
}

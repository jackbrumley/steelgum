use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{Context, Task};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use steelgum::review::{ObjectChange, ObjectChanges};
use steelgum::scene_edit::{ObjectProperties, SceneEdit, apply_scene_edit};

use crate::live_bridge::{
    EDITOR_POLL_INTERVAL, PropertyChanges, Query, Revision, Session, take_requests,
};
use crate::viewport::PendingScreenshot;

use super::{Job, ReviewWindow, RunState, state_directory};

enum Reply {
    Json(Value),
    Edit(Task<Result<Value>>),
    Screenshot(PendingScreenshot, Value),
}

impl ReviewWindow {
    pub(crate) fn start_agent_bridge(&mut self, cx: &mut Context<Self>) {
        let result = state_directory()
            .context("No Steelgum state directory is available")
            .and_then(|path| Session::start(&path));
        match result {
            Ok(session) => self.serve_agent_bridge(session, cx),
            Err(error) => eprintln!("Could not start the Steelgum live agent bridge: {error:#}"),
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
                        eprintln!("Could not read Steelgum live requests: {error:#}");
                        break;
                    }
                };
                for incoming in requests {
                    let query = &incoming.query;
                    let Ok(reply) = window.update(cx, |window, cx| window.agent_reply(query, cx))
                    else {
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
                            incoming.respond(result.map_err(|error| format!("{error:#}")))
                        })
                        .await;
                    if let Err(error) = answered {
                        eprintln!("Could not answer a Steelgum live request: {error:#}");
                    }
                }
            }
        });
        self.agent_bridge = Some(session.attach(task));
    }

    fn agent_reply(&mut self, query: &Query, cx: &mut Context<Self>) -> Result<Reply> {
        ensure!(
            !self.projects.closed || matches!(query, Query::Status),
            "Open a project first."
        );
        match query {
            Query::Status => Ok(Reply::Json(self.agent_status())),
            Query::ListObjects => Ok(Reply::Json(self.agent_objects())),
            Query::EditObject {
                worktree,
                scene,
                expected_sha256,
                object_id,
                changes,
            } => self.agent_edit(worktree, scene, expected_sha256, object_id, changes, cx),
            Query::Capture {
                object_id,
                revision,
            } => self.agent_capture(object_id.as_deref(), *revision),
        }
    }

    /// Apply an agent's edit with an Undo entry when this window shows the scene.
    fn agent_edit(
        &mut self,
        worktree: &Path,
        scene: &Path,
        expected_sha256: &str,
        object_id: &str,
        changes: &PropertyChanges,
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
        let object = self
            .project
            .review
            .after()
            .object(object_id)
            .with_context(|| format!("{} has no object {object_id:?}", scene.display()))?;
        let before = serde_json::to_value(object)?;
        let mut properties = ObjectProperties::from(object);
        changes.apply(&mut properties);
        let edit = SceneEdit::Properties {
            id: object_id.to_owned(),
            properties,
        };
        let (worktree, scene, expected) =
            (worktree.to_owned(), scene.to_owned(), expected.to_owned());
        self.definitions.writing = true;
        cx.notify();
        Ok(Reply::Edit(cx.spawn(async move |view, cx| {
            let path = scene.clone();
            let result = cx
                .background_executor()
                .spawn(async move { apply_scene_edit(&worktree, &path, &expected, edit) })
                .await;
            view.update(cx, |view, cx| {
                view.definitions.writing = false;
                cx.notify();
                let receipt = result?;
                let after = steelgum::Scene::from_json(&receipt.after)?;
                let data = json!({
                    "applied": true,
                    "scene": scene,
                    "object_id": receipt.object_id,
                    "working_sha256": scene_sha256(&receipt.after),
                    "before": before,
                    "after": after.object(&receipt.object_id),
                    "undo": "The open Steelgum window recorded this edit in its Undo history.",
                });
                view.record_scene_edit(receipt, "agent edit");
                view.refresh(cx);
                Ok::<_, anyhow::Error>(data)
            })?
        })))
    }

    fn agent_status(&self) -> Value {
        let phase = match self.run_state {
            RunState::Idle => "idle",
            RunState::Running(Job::Build) => "building",
            RunState::Running(Job::Play) => "playing",
            RunState::Running(Job::Playtest) => "playtesting",
            RunState::Finished(Ok(_)) => "finished",
            RunState::Finished(Err(_)) => "failed",
        };
        json!({
            "protocol": 1,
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
            "job": {
                "phase": phase,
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
        let capture = if object_id.is_some() {
            self.viewport.capture_framed(&view)?
        } else {
            self.viewport.capture(&view)?
        };
        Ok(Reply::Screenshot(
            capture,
            json!({
                "project": project,
                "scene_sha256": format!("{:x}", Sha256::digest(scene.as_bytes())),
                "object_id": view.selection,
                "framed_object": object_id.is_some(),
                "projection": if view.top_down { "2d" } else { "3d" },
            }),
        ))
    }

    fn agent_project(&self, before: bool) -> Value {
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
    use std::time::{Duration, Instant};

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
        let edit_plate = |scene: &Path| Query::EditObject {
            worktree: worktree.canonicalize().unwrap(),
            scene: scene.to_owned(),
            expected_sha256: expected_sha256.clone(),
            object_id: "plate".to_owned(),
            changes: PropertyChanges {
                center: Some([2., 0., 1.]),
                ..PropertyChanges::default()
            },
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
        assert_eq!(moved["before"]["id"], "plate");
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
            let started = Instant::now();
            while !client.is_finished() {
                ensure!(
                    started.elapsed() < Duration::from_secs(3),
                    "Live editor did not answer the test client"
                );
                app.advance_clock(EDITOR_POLL_INTERVAL);
                app.run_until_parked();
                thread::sleep(Duration::from_millis(10));
            }
            client.join().unwrap()
        })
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

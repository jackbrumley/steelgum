//! The live bridge driven through a headless editor window.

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
    assert_eq!(moved["changed"][0]["id"], "plate");
    assert_eq!(
        moved["changed"][0]["uuid"], moved["objects"][0]["uuid"],
        "each change gives the record's UUID"
    );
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

/// Send `query` with no project expectation, as `steelgum --live` does.
fn call_live(
    app: &mut HeadlessAppContext,
    directory: &std::path::Path,
    query: Query,
) -> Result<Value> {
    let request = Request {
        query,
        expected_project: None,
    };
    send_live(app, directory, &request)
}

fn send_live(
    app: &mut HeadlessAppContext,
    directory: &std::path::Path,
    request: &Request,
) -> Result<Value> {
    thread::scope(|scope| -> Result<Value> {
        let client = scope.spawn(|| crate::live_bridge::client::query_at(directory, request));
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
                data["changes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| { item["id"] == "plate" && item["fields"] == json!(["color"]) })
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

#[test]
fn live_queries_expecting_another_project_are_refused_by_the_window() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let project = super::super::starter::create(directory.path().to_owned(), "Main")?;
    let shown = project.repo.canonicalize()?;
    let other = directory.path().join("branch");
    std::fs::create_dir_all(&other)?;
    let other = other.canonicalize()?;
    let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
    let session = Session::start(directory.path())?;
    let _window = app.new(|cx| {
        let mut window = ReviewWindow::new(project.into_project(), cx);
        window.serve_agent_bridge(session, cx);
        window
    });
    app.run_until_parked();
    let expecting = |expected: &Path, query: Query| Request {
        query,
        expected_project: Some(expected.to_owned()),
    };
    for query in [
        Query::ListObjects,
        Query::Capture {
            object_id: None,
            revision: None,
        },
        Query::RunCommand {
            id: "panel.objects".to_owned(),
            arguments: serde_json::Map::new(),
        },
    ] {
        let refused = send_live(&mut app, directory.path(), &expecting(&other, query))
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("wrong project")
                && refused.contains(&shown.display().to_string())
                && refused.contains(&other.display().to_string()),
            "{refused}"
        );
    }
    let status = send_live(
        &mut app,
        directory.path(),
        &expecting(&other, Query::Status),
    )?;
    assert_eq!(status["session_project"], json!(other));
    assert!(status["project_mismatch"].is_string());
    let objects = send_live(
        &mut app,
        directory.path(),
        &expecting(&shown, Query::ListObjects),
    )?;
    assert!(objects["objects"].is_array());
    Ok(())
}

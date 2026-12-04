//! Commands run against a headless editor window, as an agent runs them.

use std::sync::Arc;

use gpui::{AppContext, Entity, HeadlessAppContext};
use gpui_wgpu::CosmicTextSystem;
use serde_json::{Value, json};
use steelgum::Scene;
use steelgum::review::SceneReview;

use crate::editor::{Project, ReviewWindow};

const SCENE: &str = r#"{"version":2,
  "groups":[{"id":"shack","name":"Shack","members":["wall-a","wall-b"]}],
  "objects":[
    {"id":"mannequin","center":[10,0.9,0],"size":[0.5,1.8,0.3],"color":[200,200,200],"solid":true},
    {"id":"wall-a","center":[-5,1.5,0],"size":[0.2,3,4],"color":[90,90,90],"solid":true},
    {"id":"wall-b","center":[-1,1.5,0],"size":[0.2,3,4],"color":[90,90,90],"solid":true}]}"#;

fn window() -> (HeadlessAppContext, Entity<ReviewWindow>) {
    let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
    let scene = || Scene::from_json(SCENE).unwrap();
    let project = Project::demo(SceneReview::new(scene(), scene()));
    let view = app.new(|cx| ReviewWindow::new(project, cx));
    (app, view)
}

fn run(
    app: &mut HeadlessAppContext,
    view: &Entity<ReviewWindow>,
    id: &str,
    arguments: Value,
) -> Value {
    let arguments = serde_json::from_value(arguments).unwrap();
    app.update(|cx| {
        view.update(cx, |view, cx| {
            view.agent_run_command(id, &arguments, None, cx)
        })
    })
    .unwrap_or_else(|error| panic!("{id}: {error:#}"))
}

#[test]
fn focus_frames_a_group_and_reports_its_kind() {
    let (mut app, view) = window();
    let focused = run(
        &mut app,
        &view,
        "viewport.focus_object",
        json!({"object_id": "shack"}),
    );
    let state = &focused["state"];
    assert_eq!(state["selected_object"], "shack");
    assert_eq!(state["selected_kind"], "group");
    assert_eq!(state["viewport"]["focused"], true);
    // A headless window draws nothing, so its camera is never moving.
    assert_eq!(state["viewport"]["camera_moving"], false);
    let object = run(
        &mut app,
        &view,
        "object.select",
        json!({"object_id": "mannequin"}),
    );
    assert_eq!(object["state"]["selected_kind"], "object");
}

#[test]
fn switching_panels_keeps_the_selection_and_the_focus() {
    let (mut app, view) = window();
    run(
        &mut app,
        &view,
        "viewport.focus_object",
        json!({"object_id": "mannequin"}),
    );
    for panel in [
        "panel.agents",
        "panel.scenes",
        "panel.settings",
        "panel.objects",
    ] {
        let state = run(&mut app, &view, panel, json!({}))["state"].clone();
        assert_eq!(state["selected_object"], "mannequin", "{panel}");
        assert_eq!(state["viewport"]["focused"], true, "{panel}");
    }
}

#[test]
fn opening_a_scene_names_a_path_that_is_not_one() {
    let (mut app, view) = window();
    let arguments = serde_json::from_value(json!({"path": "notes/plan.md"})).unwrap();
    let refused = app
        .update(|cx| {
            view.update(cx, |view, cx| {
                view.agent_run_command("scene.open", &arguments, None, cx)
            })
        })
        .expect_err("a file outside the scenes is refused");
    assert!(
        format!("{refused:#}").contains("notes/plan.md is not a scene of this project"),
        "{refused:#}"
    );
}

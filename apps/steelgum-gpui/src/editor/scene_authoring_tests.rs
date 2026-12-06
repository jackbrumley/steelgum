use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use gpui::{
    AppContext, HeadlessAppContext, Keystroke, WindowHandle, current_headless_renderer, px, size,
};
use gpui_wgpu::CosmicTextSystem;
use steelgum::Scene;

use super::*;
use crate::editor::Project;

const SCENE: &str = r#"{"version":1,"objects":[
{"id":"trigger","center":[0,0,1],"size":[1,0.1,1],"color":[70,140,90],"solid":false},
{"id":"door","center":[0,1,-1],"size":[1,2,0.2],"color":[100,90,130],"solid":true}
]}"#;

#[test]
#[ignore = "requires an available Vulkan adapter"]
fn inspector_saves_a_trigger_and_can_undo_and_redo() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let root = directory.path();
    let scene = Path::new("scene.json");
    let alternate = Path::new("alternate.json");
    for path in [scene, alternate] {
        std::fs::write(
            root.join(path),
            steelgum::scene_fixture::upgrade(SCENE, path),
        )?;
    }
    let git = |arguments: &[&str]| -> Result<()> {
        let status = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Steelgum",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(arguments)
            .status()?;
        ensure!(status.success(), "could not prepare test repository");
        Ok(())
    };
    git(&["init", "-q"])?;
    git(&["add", "scene.json", "alternate.json"])?;
    git(&["commit", "-qm", "Initial scene"])?;

    let project = Project::open(root.to_owned(), scene.to_owned())?;
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let window = app.open_window(size(px(1100.), px(720.)), |window, cx| {
        cx.new(|cx| {
            let mut view = ReviewWindow::new(project, cx);
            view.show_tool(Tool::Objects);
            view.select_object("trigger".into(), cx);
            view.begin_properties("trigger", window, cx);
            view
        })
    })?;
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            let draft = view.definitions.authoring.draft.as_mut().unwrap();
            draft.fields[0] = LineInput::new("1,0,2".to_owned());
            draft.fields[1] = LineInput::new("2,0.2,1".to_owned());
            draft.trigger = true;
            draft.target = Some("door".to_owned());
            cx.notify();
        })
    })?;
    app.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))?;
    if let Some(directory) = std::env::var_os("STEELGUM_SNAPSHOT_DIR").map(PathBuf::from) {
        std::fs::create_dir_all(&directory)?;
        app.capture_screenshot(window.into())?
            .save(directory.join("steelgum-scene-authoring.png"))?;
    }
    app.update(|cx| window.update(cx, |view, _, cx| view.apply_properties(cx)))?;
    settle(&mut app, window)?;
    let edited = std::fs::read_to_string(root.join(scene))?;
    let parsed = Scene::from_json(&edited)?;
    let trigger = parsed.object("trigger").unwrap();
    assert_eq!(trigger.center, [1., 0., 2.]);
    assert_eq!(trigger.size, [2., 0.2, 1.]);
    assert_eq!(
        trigger.behavior,
        Some(Behavior::OpenDoorOnEnter {
            target: parsed.object("door").unwrap().uuid,
            lift: 3.
        })
    );

    app.update(|cx| {
        window.update(cx, |view, window, cx| {
            view.workspace_focus.focus(window, cx)
        })
    })?;
    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_keystroke(Keystroke::parse("ctrl-z").unwrap(), cx);
    })?;
    settle(&mut app, window)?;
    assert_eq!(std::fs::read_to_string(root.join(scene))?, SCENE);

    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_keystroke(Keystroke::parse("ctrl-shift-z").unwrap(), cx);
    })?;
    settle(&mut app, window)?;
    assert_eq!(std::fs::read_to_string(root.join(scene))?, edited);

    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.open_scene_from_browser(alternate.to_owned(), cx)
        })
    })?;
    settle(&mut app, window)?;
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            assert_eq!(view.history_scene(), Some(alternate));
            assert!(view.scene_history_buttons(cx).is_none());
            view.open_scene_from_browser(scene.to_owned(), cx);
        })
    })?;
    settle(&mut app, window)?;
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            assert_eq!(view.history_scene(), Some(scene));
            assert!(view.scene_history_buttons(cx).is_some());
        })
    })?;
    Ok(())
}

fn settle(app: &mut HeadlessAppContext, window: WindowHandle<ReviewWindow>) -> Result<()> {
    let started = Instant::now();
    loop {
        app.run_until_parked();
        if !app
            .update(|cx| window.update(cx, |view, _, _| view.definitions.writing || view.loading))?
        {
            return Ok(());
        }
        ensure!(
            started.elapsed() < Duration::from_secs(5),
            "editor write timed out"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

use std::path::Path;
use std::sync::Arc;

use gpui::{
    AppContext, Entity, HeadlessAppContext, Render, Window, current_headless_renderer, div,
    prelude::*, px, size,
};
use gpui_wgpu::CosmicTextSystem;

use super::*;
use crate::agent_activity::{Camera, Client, NewEntry, NewImage, Session, sessions};
use crate::editor::Project;

/// The Agents section beside the Agent Activity pane, as the workspace lays them out.
struct AgentsSidebar {
    review: Entity<ReviewWindow>,
}

impl Render for AgentsSidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (navigation, pane) = self.review.update(cx, |view, cx| {
            (view.agents_navigation(cx), view.agent_entry_properties(cx))
        });
        div()
            .size_full()
            .flex()
            .bg(crate::ui::tokens::PANEL)
            .text_color(crate::ui::tokens::TEXT)
            .child(div().w(px(258.)).p(px(12.)).child(navigation))
            .child(div().flex_1().p(px(12.)).child(pane))
    }
}

fn session(agent: Option<&str>) -> Session {
    Session {
        server_pid: 4120,
        server_started: "2026-12-04T09:58:11.204+10:00".to_owned(),
        parent_pid: Some(4100),
        client: Some(Client {
            name: "claude-code".to_owned(),
            version: Some("2.1.0".to_owned()),
        }),
        agent: agent.map(str::to_owned),
        client_directory: None,
    }
}

/// A small solid PNG standing in for a render.
fn png(folder: &Path) -> anyhow::Result<std::path::PathBuf> {
    let path = folder.join("render.png");
    image::RgbaImage::from_pixel(64, 48, image::Rgba([200, 120, 40, 255])).save(&path)?;
    Ok(path)
}

#[test]
#[ignore = "requires an available Vulkan adapter"]
fn shows_sessions_agents_calls_and_an_opened_image() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let worktree = folder.path().join("game");
    let state = folder.path().join("state");
    let source = png(folder.path())?;
    agent_activity::record(
        &state,
        &worktree,
        &session(None),
        NewEntry {
            tool: "steelgum_scene".to_owned(),
            summary: "Read scenes/room.json (4 objects)".to_owned(),
            ..NewEntry::default()
        },
    )?;
    let errors = agent_activity::record(
        &state,
        &worktree,
        &session(Some("groundsector-1a/roof-check")),
        NewEntry {
            tool: "steelgum_render".to_owned(),
            summary: "Rendered 1 isolated view(s)".to_owned(),
            objects: vec!["plate".to_owned(), "missing-object".to_owned()],
            images: vec![NewImage {
                name: "front".to_owned(),
                source,
                camera: Some(Camera {
                    eye: [0., 2., -4.],
                    target: [0., 0., 0.],
                    up: [0., 1., 0.],
                    vertical_fov_degrees: Some(30.),
                    orthographic_height: None,
                }),
            }],
            ..NewEntry::default()
        },
    )?;
    assert!(errors.is_empty(), "{errors:?}");
    let log = agent_activity::read_log(&state, &worktree)?;
    let session_key = log.entries[0].session.key();
    let agent_key = format!("{session_key}/groundsector-1a/roof-check");

    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let project = Project::demo(crate::demo()?);
    let window = app.open_window(size(px(760.), px(620.)), |_, cx| {
        let review = cx.new(|cx| {
            let mut review = ReviewWindow::new(project, cx);
            review.agents.log = Some(Ok(Arc::new(log)));
            review.agents.expanded = [session_key.clone(), agent_key.clone()].into();
            review.agents.opened = Some((2, 0));
            review
        });
        cx.new(|_| AgentsSidebar { review })
    })?;
    app.run_until_parked();
    let mut frame = app.capture_screenshot(window.into())?;
    // Thumbnails load in the background; draw again once they have.
    for _ in 0..20 {
        app.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(50));
        frame = app.capture_screenshot(window.into())?;
    }
    let colour_present = |colour: u32| {
        let [_, red, green, blue] = colour.to_be_bytes();
        frame
            .pixels()
            .any(|pixel| pixel.0[..3] == [red, green, blue])
    };
    assert!(
        colour_present(sessions::colour(&session_key)),
        "session colour dot"
    );
    assert!(
        colour_present(sessions::colour(&agent_key)),
        "agent colour dot"
    );
    let render_pixels = frame
        .pixels()
        .filter(|pixel| pixel.0[..3] == [200, 120, 40])
        .count();
    // The thumbnail and the enlarged image both show the render.
    assert!(render_pixels > 72 * 54, "{render_pixels} render pixels");
    Ok(())
}

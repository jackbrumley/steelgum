use std::sync::Arc;

use gpui::{
    App, AppContext, Entity, HeadlessAppContext, Keystroke, MouseButton, MouseDownEvent,
    MouseUpEvent, PlatformInput, Point, Window, current_headless_renderer, point, px, size,
};
use gpui_wgpu::CosmicTextSystem;

use super::*;
use crate::editor::Project;

struct RendererMenu(Entity<ReviewWindow>);

impl gpui::Render for RendererMenu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0.update(cx, |view, cx| {
            div()
                .w(px(290.))
                .child(view.preview_renderer_menu(cx))
                .child(note("Setting below the menu"))
        })
    }
}

fn click(window: &mut Window, cx: &mut App, position: Point<Pixels>) {
    window.simulate_mouse_move(position, cx);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
}

#[test]
#[ignore = "requires an available Vulkan adapter"]
fn renderer_menu_opens_and_dismisses_with_mouse_and_keyboard() -> anyhow::Result<()> {
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let project = Project::demo(crate::demo()?);
    let window = app.open_window(size(px(400.), px(240.)), |_, cx| {
        let review = cx.new(|cx| {
            let mut view = ReviewWindow::new(project, cx);
            view.settings.viewport.renderer = PreviewRenderer::Bevy;
            view
        });
        cx.new(|_| RendererMenu(review))
    })?;
    let menu_index = |app: &mut HeadlessAppContext| {
        app.update(|cx| {
            let menu = window.read(cx)?;
            Ok::<_, anyhow::Error>(menu.0.read(cx).project_controls.renderer_menu_index)
        })
    };
    let trigger = point(px(100.), px(33.));
    let closed = app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| click(window, cx, trigger))?;
    let open = app.capture_screenshot(window.into())?;
    assert_eq!(menu_index(&mut app)?, Some(0));
    assert_ne!(open, closed);

    app.update_window(window.into(), |_, window, cx| click(window, cx, trigger))?;
    app.capture_screenshot(window.into())?;
    assert_eq!(menu_index(&mut app)?, None);

    app.update_window(window.into(), |_, window, cx| click(window, cx, trigger))?;
    app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_keystroke(Keystroke::parse("down").unwrap(), cx);
    })?;
    assert_eq!(menu_index(&mut app)?, Some(1));
    app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx);
    })?;
    assert_eq!(menu_index(&mut app)?, None);

    app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| click(window, cx, trigger))?;
    app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| {
        click(window, cx, point(px(100.), px(66.)));
    })?;
    assert_eq!(menu_index(&mut app)?, None);

    app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| click(window, cx, trigger))?;
    app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| {
        click(window, cx, point(px(320.), px(71.)));
    })?;
    assert_eq!(menu_index(&mut app)?, None);
    Ok(())
}

use std::sync::Arc;

use gpui::{
    App, AppContext, HeadlessAppContext, Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PlatformInput, ScrollDelta, ScrollWheelEvent, WindowHandle,
    current_headless_renderer, point, px, size,
};
use gpui_wgpu::CosmicTextSystem;

use super::*;

#[test]
#[ignore = "requires an available Vulkan adapter"]
fn viewport_quality_changes_the_frame_without_moving_pick_targets() -> Result<()> {
    use crate::settings::{RenderScale, Shadows};

    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let sample = Project::demo(crate::demo()?);
    let window = app.open_window(size(px(980.), px(650.)), |window, cx| {
        cx.new(|cx| {
            let mut workspace = ReviewWindow::new(sample, cx);
            workspace.navigation_width = recent::DEFAULT_SIDEBAR_WIDTH;
            workspace.focus(window, cx);
            workspace
        })
    })?;
    let mut read_frame = |scale, shadows| -> Result<_> {
        app.update(|cx| {
            window.update(cx, |view, _, cx| {
                view.settings.viewport.quality.render_scale = scale;
                view.settings.viewport.quality.shadows = shadows;
                cx.notify();
            })
        })?;
        capture_viewport_frame(&mut app, window)?;
        let (capture, pointer) = app.update(|cx| {
            window.update(cx, |view, _, _| {
                (
                    view.viewport.capture(&view.viewport_view()),
                    view.viewport.viewport_pointer(Some("plate")),
                )
            })
        })?;
        Ok((image::load_from_memory(&capture?()?)?, pointer))
    };
    let (full, full_pointer) = read_frame(RenderScale::Full, Shadows::High)?;
    let (half, half_pointer) = read_frame(RenderScale::Half, Shadows::High)?;
    assert_eq!(half.width(), full.width() / 2);
    assert_eq!(half.height(), full.height() / 2);
    assert!(full_pointer.is_some());
    assert_eq!(half_pointer, full_pointer);
    let (unshadowed, _) = read_frame(RenderScale::Half, Shadows::Off)?;
    assert_ne!(half.as_bytes(), unshadowed.as_bytes());
    let (restored, _) = read_frame(RenderScale::Full, Shadows::High)?;
    assert_eq!(full.as_bytes(), restored.as_bytes());
    Ok(())
}

#[test]
#[ignore = "requires an available Vulkan adapter"]
fn renders_the_two_revisions_into_a_gpui_surface() -> Result<()> {
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let sample = Project::demo(crate::demo()?);
    let window = app.open_window(size(px(980.), px(650.)), |window, cx| {
        cx.new(|cx| {
            let mut workspace = ReviewWindow::new(sample, cx);
            workspace.navigation_width = recent::DEFAULT_SIDEBAR_WIDTH;
            workspace.properties_width = workspace::PANE_WIDTH;
            workspace.show_tool(Tool::Changes);
            workspace.focus(window, cx);
            workspace
        })
    })?;
    let after = capture_viewport_frame(&mut app, window)?;
    let (capture, framed, restored) = app.update(|cx| {
        window.update(cx, |review, _, _| -> Result<_> {
            let view = review.viewport_view();
            let capture = review.viewport.capture(&view)?;
            let framed = review.viewport.capture_framed(&View {
                selection: Some("door".into()),
                focus: true,
                ..view.clone()
            })?;
            let restored = review.viewport.capture(&view)?;
            Ok((capture, framed, restored))
        })
    })??;
    let pixels = capture()?;
    let image = image::load_from_memory(&pixels)?;
    assert!(image.width() > 100 && image.height() > 100);
    assert_ne!(pixels, framed()?, "the object should get its own framing");
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.show_tool(Tool::Objects);
            cx.notify();
        })
    })?;
    let assets = capture_viewport_frame(&mut app, window)?;
    assert_eq!(
        pixels,
        restored()?,
        "a pending capture must keep the frame that was visible when it was requested"
    );
    let grip = point(px(724.), px(280.));
    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: grip,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: grip,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        move_drag(window, cx, point(px(660.), grip.y));
    })?;
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert!(
                view.properties_width > workspace::PANE_WIDTH,
                "dragging left should widen Properties"
            );
        })
    })?;
    app.update_window(window.into(), |_, window, cx| {
        move_drag(window, cx, point(px(760.), grip.y))
    })?;
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert!(
                view.properties_width < workspace::PANE_WIDTH,
                "dragging right should narrow Properties"
            );
        })
    })?;
    app.update_window(window.into(), |_, window, cx| {
        move_drag(window, cx, grip);
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: grip,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert!(
                view.resize_origin.is_none(),
                "dropping should end the resize"
            );
        })
    })?;
    let _ = capture_viewport_frame(&mut app, window)?;
    let (first_object, next_object) = app.update(|cx| {
        window.update(cx, |view, _, _| {
            (
                view.objects_scroll.bounds_for_item(0).unwrap(),
                view.objects_scroll.bounds_for_item(1).unwrap(),
            )
        })
    })?;
    assert!(first_object.size.height < crate::ui::tokens::CONTROL_HEIGHT);
    assert_eq!(first_object.bottom(), next_object.origin.y);
    let objects_header = point(first_object.center().x, first_object.origin.y - px(10.));
    app.update_window(window.into(), |_, window, cx| {
        window.simulate_mouse_move(objects_header, cx);
    })?;
    let _ = capture_viewport_frame(&mut app, window)?;
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert!(view.hovered_tool == Some(Tool::Objects));
        })
    })?;
    app.update_window(window.into(), |_, window, cx| {
        click(window, cx, first_object.center());
    })?;
    let selected = capture_viewport_frame(&mut app, window)?;
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert!(view.hovered_tool.is_none());
            assert_eq!(view.selected.as_deref(), Some("floor"));
        })
    })?;
    // Exclude the tools and scene chrome. Selection must change the scene image.
    assert!(
        (assets.height() / 5..assets.height() * 9 / 10).any(|y| {
            (assets.width() / 4..assets.width() * 7 / 10)
                .any(|x| assets.get_pixel(x, y) != selected.get_pixel(x, y))
        }),
        "asset selection should move the viewport outline"
    );
    app.update_window(window.into(), |_, window, cx| middle_drag(window, cx))?;
    let panned_3d = capture_viewport_frame(&mut app, window)?;
    assert_ne!(selected, panned_3d, "middle drag should pan the 3D view");
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.viewport.reset_pan();
            view.top_down = true;
            cx.notify();
        })
    })?;
    let _ = capture_viewport_frame(&mut app, window)?;
    let plate = app
        .update(|cx| {
            window.update(cx, |view, _, _| {
                view.viewport.viewport_pointer(Some("plate"))
            })
        })?
        .expect("pressure plate in the rendered viewport");
    app.update_window(window.into(), |_, window, cx| click(window, cx, plate))?;
    app.run_until_parked();
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert_eq!(view.selected.as_deref(), Some("plate"));
        })
    })?;

    app.update(|cx| {
        window.update(cx, |view, window, cx| {
            view.show_tool(Tool::Changes);
            view.selected = Some("plate".into());
            view.before = true;
            view.top_down = false;
            view.viewport.reset_pan();
            window.refresh();
            cx.notify();
        })
    })?;
    let before = capture_viewport_frame(&mut app, window)?;
    let camera_position = |app: &mut HeadlessAppContext| {
        app.update(|cx| {
            window.update(cx, |view, _, _| {
                bevy::prelude::Vec3::from_array(view.viewport.displayed_camera_position().unwrap())
            })
        })
    };
    let eye = camera_position(&mut app)?;
    let viewport_pixels = |app: &mut HeadlessAppContext| -> Result<Vec<u8>> {
        let capture = app.update(|cx| {
            window.update(cx, |view, _, _| {
                view.viewport.capture(&view.viewport_view())
            })
        })??;
        capture()
    };
    let normal = viewport_pixels(&mut app)?;
    app.update_window(window.into(), |_, window, cx| scroll_view(window, cx))?;
    capture_viewport_frame(&mut app, window)?;
    assert_eq!(
        normal,
        viewport_pixels(&mut app)?,
        "3D wheel input must leave the view alone"
    );

    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: point(px(420.), px(320.)),
                button: MouseButton::Right,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
    })?;
    capture_viewport_frame(&mut app, window)?;
    assert_ne!(
        normal,
        viewport_pixels(&mut app)?,
        "right-click should magnify the viewport"
    );
    assert!(eye.abs_diff_eq(camera_position(&mut app)?, 0.0001));

    app.update_window(window.into(), |_, window, cx| {
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: point(px(10.), px(10.)),
                button: MouseButton::Right,
                click_count: 1,
                modifiers: gpui::Modifiers::default(),
            }),
            cx,
        );
    })?;
    capture_viewport_frame(&mut app, window)?;
    assert_eq!(
        normal,
        viewport_pixels(&mut app)?,
        "release outside the viewport must restore the lens"
    );
    assert!(eye.abs_diff_eq(camera_position(&mut app)?, 0.0001));

    app.update_window(window.into(), |_, window, cx| {
        drag(window, cx, MouseButton::Left, gpui::Modifiers::default());
    })?;
    let looked = capture_viewport_frame(&mut app, window)?;
    assert_ne!(
        before, looked,
        "left drag should change the viewing direction"
    );
    assert!(eye.abs_diff_eq(camera_position(&mut app)?, 0.0001));

    app.update_window(window.into(), |_, window, cx| {
        drag(
            window,
            cx,
            MouseButton::Left,
            gpui::Modifiers {
                alt: true,
                ..Default::default()
            },
        );
    })?;
    let orbited = capture_viewport_frame(&mut app, window)?;
    assert_ne!(looked, orbited, "Alt + left drag should orbit the 3D view");
    assert!(!eye.abs_diff_eq(camera_position(&mut app)?, 0.0001));
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert_eq!(
                view.selected.as_deref(),
                Some("plate"),
                "camera drags must preserve the selection"
            );
        })
    })?;

    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.menu_open = false;
            view.top_down = true;
            cx.notify();
        })
    })?;
    let top_down = capture_viewport_frame(&mut app, window)?;
    assert_ne!(before, top_down, "2D should change the displayed frame");
    app.update_window(window.into(), |_, window, cx| middle_drag(window, cx))?;
    let panned_2d = capture_viewport_frame(&mut app, window)?;
    assert_ne!(top_down, panned_2d, "middle drag should pan the 2D view");
    app.update_window(window.into(), |_, window, cx| scroll_view(window, cx))?;
    let zoomed_2d = capture_viewport_frame(&mut app, window)?;
    assert_ne!(
        panned_2d, zoomed_2d,
        "the wheel should still zoom the 2D view"
    );

    app.update_window(window.into(), |_, window, cx| {
        assert!(window.dispatch_keystroke(Keystroke::parse("ctrl-k").unwrap(), cx));
    })?;
    let _ = capture_viewport_frame(&mut app, window)?;
    for key in ["b", "u", "enter"] {
        app.update_window(window.into(), |_, window, cx| {
            assert!(window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        })?;
    }
    app.update(|cx| {
        window.update(cx, |view, _, _| {
            assert!(view.menu_open, "search should open the collapsed menu");
            assert!(
                view.expanded_tool == Some(Tool::Build),
                "search should open the matching tool"
            );
        })
    })?;

    if let Some(directory) = std::env::var_os("STEELGUM_SNAPSHOT_DIR") {
        let directory = PathBuf::from(directory);
        std::fs::create_dir_all(&directory)?;
        before.save(directory.join("steelgum-gpui-before.png"))?;
        after.save(directory.join("steelgum-gpui-after.png"))?;
        assets.save(directory.join("steelgum-gpui-objects.png"))?;
        top_down.save(directory.join("steelgum-gpui-top-down.png"))?;
    }
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.before = false;
            view.search.clear();
            view.show_tool(Tool::Objects);
            view.select_object("plate".to_owned(), cx);
            view.focus = true;
            view.top_down = true;
            view.viewport.reset_pan();
            cx.notify();
        })
    })?;
    let _ = capture_viewport_frame(&mut app, window)?;
    let empty = app
        .update(|cx| window.update(cx, |view, _, _| view.viewport.viewport_pointer(None)))?
        .expect("empty corner of the focused viewport");
    app.update_window(window.into(), |_, window, cx| click(window, cx, empty))?;
    app.run_until_parked();
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            assert!(
                view.selected.is_none(),
                "empty viewport click should deselect"
            );
            assert!(
                view.tool.is_none(),
                "empty viewport click should close object properties"
            );
            view.show_tool(Tool::Objects);
            view.select_object("plate".to_owned(), cx);
            view.expand_tool(None);
            assert!(
                view.selected.is_none(),
                "collapsing Objects should deselect"
            );
            view.show_tool(Tool::Objects);
            view.select_object("plate".to_owned(), cx);
        })
    })?;
    let (blue_before, red_before) = count_plate_pixels(&before);
    let (blue_after, red_after) = count_plate_pixels(&after);
    assert!(
        blue_before > blue_after + 40,
        "expected blue plate in the before view ({blue_before} before, {blue_after} after)"
    );
    assert!(
        red_after > red_before + 40,
        "expected red plate in the after view ({red_before} before, {red_after} after)"
    );
    Ok(())
}

fn click(window: &mut Window, cx: &mut App, position: gpui::Point<gpui::Pixels>) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..Default::default()
        }),
        cx,
    );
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

fn move_drag(window: &mut Window, cx: &mut App, position: gpui::Point<gpui::Pixels>) {
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            ..Default::default()
        }),
        cx,
    );
}

fn scroll_view(window: &mut Window, cx: &mut App) {
    window.dispatch_event(
        PlatformInput::ScrollWheel(ScrollWheelEvent {
            position: point(px(420.), px(320.)),
            delta: ScrollDelta::Lines(point(0., 2.)),
            ..Default::default()
        }),
        cx,
    );
}

fn middle_drag(window: &mut Window, cx: &mut App) {
    drag(window, cx, MouseButton::Middle, gpui::Modifiers::default());
}

fn drag(window: &mut Window, cx: &mut App, button: MouseButton, modifiers: gpui::Modifiers) {
    let start = point(px(420.), px(320.));
    let end = point(px(480.), px(345.));
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            button,
            click_count: 1,
            modifiers,
            ..Default::default()
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: end,
            pressed_button: Some(button),
            modifiers,
        }),
        cx,
    );
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: end,
            button,
            click_count: 1,
            modifiers,
        }),
        cx,
    );
}

fn count_plate_pixels(image: &image::RgbaImage) -> (usize, usize) {
    let mut blue = 0;
    let mut red = 0;
    let minimum_x = image.width() / 4;
    let viewport_y = image.height() / 5..image.height() * 9 / 10;
    for (x, y, pixel) in image.enumerate_pixels() {
        if x < minimum_x || !viewport_y.contains(&y) {
            continue;
        }
        let [r, g, b, _] = pixel.0.map(i16::from);
        blue += usize::from(b - r > 36 && b - g > 12 && g - r > 8);
        red += usize::from(r - g > 44 && r - b > 35 && (g - b).abs() < 40);
    }
    (blue, red)
}

fn capture_viewport_frame(
    app: &mut HeadlessAppContext,
    window: WindowHandle<ReviewWindow>,
) -> Result<image::RgbaImage> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.run_until_parked();
        let image = app.capture_screenshot(window.into())?;
        let pending =
            app.update(|cx| window.update(cx, |view, _, _| view.viewport.frame_pending()))??;
        if !pending {
            return Ok(image);
        }
        anyhow::ensure!(
            Instant::now() < deadline,
            "The requested viewport frame did not arrive"
        );
        std::thread::sleep(Duration::from_millis(8));
    }
}

#[path = "software_viewport_tests.rs"]
mod software_viewport;

use super::*;

#[test]
#[ignore = "requires an available Vulkan adapter for GPUI presentation"]
fn software_preview_navigates_without_starting_bevy() -> Result<()> {
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let sample = Project::demo(crate::demo()?);
    let window = app.open_window(size(px(980.), px(650.)), |window, cx| {
        cx.new(|cx| {
            let mut workspace = ReviewWindow::new(sample, cx);
            workspace.settings.viewport.renderer = crate::settings::PreviewRenderer::Software;
            workspace.settings.viewport.quality.flat_lighting = true;
            workspace.focus(window, cx);
            workspace
        })
    })?;
    app.run_until_parked();
    let after = app.capture_screenshot(window.into())?;
    assert_eq!(
        app.update(|cx| window.update(cx, |view, _, _| view.viewport.rendered_frames()))?,
        0
    );
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.before = true;
            cx.notify();
        })
    })?;
    app.run_until_parked();
    let before = app.capture_screenshot(window.into())?;
    assert_ne!(count_plate_pixels(&before), count_plate_pixels(&after));
    app.update_window(window.into(), |_, window, cx| {
        drag(window, cx, MouseButton::Left, gpui::Modifiers::default());
    })?;
    app.run_until_parked();
    let looked = app.capture_screenshot(window.into())?;
    assert_ne!(before, looked, "left drag must update the software camera");
    app.update_window(window.into(), |_, window, cx| middle_drag(window, cx))?;
    app.run_until_parked();
    let panned = app.capture_screenshot(window.into())?;
    assert_ne!(looked, panned, "middle drag must pan the software camera");
    Ok(())
}

#[test]
#[ignore = "requires a configured Godot worker and Vulkan presentation"]
fn godot_worker_updates_the_shared_viewport() -> Result<()> {
    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let sample = Project::demo(crate::demo()?);
    let window = app.open_window(size(px(980.), px(650.)), |window, cx| {
        cx.new(|cx| {
            let mut workspace = ReviewWindow::new(sample, cx);
            workspace.settings.viewport.renderer = crate::settings::PreviewRenderer::Godot;
            workspace.settings.viewport.quality.flat_lighting = true;
            workspace.focus(window, cx);
            workspace
        })
    })?;

    let mut previous = None;
    for index in 0..2 {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            app.run_until_parked();
            let image = app.capture_screenshot(window.into())?;
            if count_plate_pixels(&image).1 > 200 && previous.as_ref() != Some(&image) {
                previous = Some(image);
                break;
            }
            anyhow::ensure!(
                Instant::now() < deadline,
                "Godot viewport frame {index} did not arrive"
            );
            std::thread::sleep(Duration::from_millis(25));
        }
        if index == 0 {
            app.update_window(window.into(), |_, window, cx| {
                drag(window, cx, MouseButton::Left, gpui::Modifiers::default());
            })?;
        }
    }
    assert_eq!(
        app.update(|cx| window.update(cx, |view, _, _| view.viewport.rendered_frames()))?,
        0
    );
    Ok(())
}

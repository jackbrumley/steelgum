use super::*;

#[test]
fn editing_a_new_field_preserves_the_text_until_an_explicit_edit() {
    let mut input = LineInput::new("Ground Sector".to_owned());
    assert!(input.selection().is_empty());
    assert_eq!(input.cursor, input.text.len());
    input.replace(input.cursor - 1..input.cursor, "");
    assert_eq!(input.text(), "Ground Secto");
    input.move_to(7, false);
    input.move_to(13.min(input.text.len()), true);
    input.replace(input.selection(), "Room");
    assert_eq!(input.text(), "Ground Room");
}

#[test]
fn word_selection_and_navigation_keep_scalar_boundaries() {
    let text = "café  next_room!";
    let mut input = LineInput::new(text.to_owned());
    input.select_word(3);
    assert_eq!(&text[input.selection()], "café");
    input.select_word(words::next(text, 0));
    assert_eq!(&text[input.selection()], "next_room");
    input.select_word(text.len());
    assert_eq!(&text[input.selection()], "!");
    assert_eq!(words::previous(text, "café  ".len()), 0);
    assert_eq!(words::next(text, 0), "café  ".len());
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires an available Vulkan adapter"]
fn caret_blinks_and_mouse_click_places_it_inside_the_value() -> anyhow::Result<()> {
    use gpui::{
        AppContext, HeadlessAppContext, MouseDownEvent, PlatformInput, Render,
        current_headless_renderer,
    };
    use gpui_wgpu::CosmicTextSystem;
    use std::sync::Arc;

    struct Sample {
        input: LineInput,
        focus: FocusHandle,
    }

    impl Render for Sample {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            gpui::div()
                .id("input-test")
                .size_full()
                .p(crate::ui::tokens::SPACE_1)
                .on_key_down(cx.listener(|view, event: &gpui::KeyDownEvent, _, cx| {
                    if view.input.handle_key(&event.keystroke, cx) {
                        cx.notify();
                        cx.stop_propagation();
                    }
                }))
                .child(self.input.element(
                    ("input", "Name"),
                    &self.focus,
                    true,
                    window,
                    cx,
                    |view| Some(&mut view.input),
                ))
        }
    }

    let mut app = HeadlessAppContext::with_platform(
        Arc::new(CosmicTextSystem::new("sans-serif")),
        Arc::new(()),
        current_headless_renderer,
    );
    let window = app.open_window(size(px(280.), px(80.)), |window, cx| {
        cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            Sample {
                input: LineInput::new("ABCDE".into()),
                focus,
            }
        })
    })?;
    let caret_on = app.capture_screenshot(window.into())?;
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.input.last_input = Instant::now() - BLINK_INTERVAL;
            cx.notify();
        })
    })?;
    let caret_off = app.capture_screenshot(window.into())?;
    assert_ne!(caret_on, caret_off, "blink must change the caret pixels");
    app.update_window(window.into(), |_, window, cx| {
        assert!(window.dispatch_keystroke(Keystroke::parse("backspace").unwrap(), cx));
    })?;
    let _ = app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| {
        let position = point(px(13.), px(19.));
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
        for key in ["shift-right", "x"] {
            assert!(window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        }
    })?;
    app.update(|cx| window.update(cx, |view, _, _| assert_eq!(view.input.text(), "xBCD")))?;
    app.update(|cx| {
        window.update(cx, |view, _, cx| {
            view.input = LineInput::new("red blue".into());
            cx.notify();
        })
    })?;
    let _ = app.capture_screenshot(window.into())?;
    app.update_window(window.into(), |_, window, cx| {
        let position = point(px(13.), px(19.));
        window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position,
                button: MouseButton::Left,
                click_count: 2,
                ..Default::default()
            }),
            cx,
        );
        window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position,
                button: MouseButton::Left,
                click_count: 2,
                ..Default::default()
            }),
            cx,
        );
        assert!(window.dispatch_keystroke(Keystroke::parse("x").unwrap(), cx));
        for key in ["home", "ctrl-right", "ctrl-backspace"] {
            assert!(window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        }
    })?;
    app.update(|cx| window.update(cx, |view, _, _| assert_eq!(view.input.text(), "blue")))?;
    Ok(())
}

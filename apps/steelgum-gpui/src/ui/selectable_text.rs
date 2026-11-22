use std::ops::Range;

use gpui::{
    ClipboardItem, Context, Div, FocusHandle, HighlightStyle, MouseButton, MouseUpEvent, Pixels,
    Point, SharedString, Stateful, StyledText, TextLayout, Window, div, prelude::*,
};

use super::tokens::SELECTED;

#[derive(Default)]
pub(crate) struct TextSelection {
    anchor: usize,
    cursor: usize,
    dragging: bool,
    snapshot: Option<SharedString>,
}

impl TextSelection {
    pub(crate) fn holds_position(&self) -> bool {
        self.snapshot.is_some()
    }

    pub(crate) fn display(&self, live: &SharedString) -> SharedString {
        // Appending preserves byte offsets. Once old lines roll out of the
        // buffer, retain the selected text until the reader clears it.
        self.snapshot
            .as_ref()
            .filter(|snapshot| !live.starts_with(snapshot.as_ref()))
            .unwrap_or(live)
            .clone()
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    fn range(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub(crate) fn element<V: 'static>(
        &self,
        label: &'static str,
        focus: &FocusHandle,
        text: SharedString,
        cx: &mut Context<V>,
        state: impl Fn(&mut V) -> &mut Self + Copy + 'static,
    ) -> Stateful<Div> {
        let selected = self.range();
        let styled =
            StyledText::new(text.clone()).with_highlights((!selected.is_empty()).then_some((
                selected,
                HighlightStyle {
                    background_color: Some(SELECTED.into()),
                    ..Default::default()
                },
            )));
        let layout = styled.layout().clone();
        let drag_layout = layout.clone();
        let mouse_focus = focus.clone();
        let click_text = text.clone();
        let finish_drag =
            move |view: &mut V, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<V>| {
                let selection = state(view);
                if selection.dragging {
                    selection.dragging = false;
                    if selection.range().is_empty() {
                        selection.clear();
                    }
                    cx.notify();
                }
            };
        div()
            .id("selectable-text")
            .w_full()
            .min_w_0()
            .track_focus(focus)
            .tab_stop(true)
            .aria_label(label)
            .cursor_text()
            .whitespace_normal()
            .child(styled)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                    let selection = state(view);
                    let index = index_at(&layout, event.position, &click_text);
                    if !event.modifiers.shift || selection.snapshot.is_none() {
                        selection.anchor = index;
                    }
                    selection.cursor = index;
                    selection.dragging = true;
                    selection.snapshot = Some(click_text.clone());
                    mouse_focus.focus(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener({
                let text = text.clone();
                move |view, event: &gpui::MouseMoveEvent, _, cx| {
                    let selection = state(view);
                    if selection.dragging && event.pressed_button == Some(MouseButton::Left) {
                        selection.cursor = index_at(&drag_layout, event.position, &text);
                        selection.snapshot = Some(text.clone());
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(finish_drag))
            .on_mouse_up_out(MouseButton::Left, cx.listener(finish_drag))
            .on_key_down(cx.listener(move |view, event: &gpui::KeyDownEvent, _, cx| {
                let selection = state(view);
                let stroke = &event.keystroke;
                let command = stroke.modifiers.control || stroke.modifiers.platform;
                match stroke.key.as_str() {
                    "a" if command => {
                        selection.anchor = 0;
                        selection.cursor = text.len();
                        selection.snapshot = Some(text.clone());
                        cx.notify();
                    }
                    "c" if command => {
                        if let Some(selected) =
                            text.get(selection.range()).filter(|s| !s.is_empty())
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(selected.to_owned()));
                        }
                    }
                    "escape" if selection.holds_position() => {
                        selection.clear();
                        cx.notify();
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
    }
}

fn index_at(layout: &TextLayout, position: Point<Pixels>, text: &str) -> usize {
    let index = layout
        .index_for_position(position)
        .unwrap_or_else(|edge| edge);
    text.floor_char_boundary(index.min(text.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_selected_bytes_when_live_output_rolls_over() {
        let snapshot = SharedString::from("scene · loaded\nplayer ready");
        let anchor = "scene · loaded\n".len();
        let mut selection = TextSelection {
            anchor,
            cursor: snapshot.len(),
            snapshot: Some(snapshot.clone()),
            dragging: false,
        };
        let appended = SharedString::from(format!("{snapshot}\nplayed"));
        assert_eq!(selection.display(&appended), appended);

        let rolled = SharedString::from("player ready\nplayed\nended");
        let displayed = selection.display(&rolled);
        assert_eq!(displayed.get(selection.range()), Some("player ready"));

        selection.clear();
        assert_eq!(selection.display(&rolled), rolled);
    }
}

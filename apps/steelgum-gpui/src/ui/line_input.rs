use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ContentMask, Context, DispatchPhase, Div, FocusHandle, Keystroke, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, ShapedLine, Stateful, TextAlign, Window, canvas, fill,
    point, prelude::*, px, size,
};

use super::field::{field_frame, focus_text_field};
use super::tokens::{FOCUS, SELECTED, TYPE_CONTROL};
use steelgum_platform::error_chain::ErrorChain;

mod native;
mod words;

const BLINK_INTERVAL: Duration = Duration::from_millis(500);

pub(crate) struct LineInput {
    text: String,
    cursor: usize,
    anchor: usize,
    dragging: bool,
    last_input: Instant,
    blink_pending: Rc<Cell<bool>>,
    scroll: Rc<Cell<Pixels>>,
    max_chars: usize,
    accepts: fn(char) -> bool,
    composition: Option<native::Composition>,
}

struct Layout {
    bounds: Bounds<Pixels>,
    line: ShapedLine,
    scroll: Pixels,
}

impl Layout {
    fn index_at(&self, x: Pixels) -> usize {
        self.line
            .closest_index_for_x(x - self.bounds.origin.x + self.scroll)
    }

    fn glyph_at(&self, x: Pixels) -> usize {
        self.line
            .index_for_x(x - self.bounds.origin.x + self.scroll)
            .unwrap_or(self.line.text.len())
    }
}

impl LineInput {
    pub(crate) fn new(text: String) -> Self {
        Self::limited(text, usize::MAX, |_| true)
    }

    pub(crate) fn limited(text: String, max_chars: usize, accepts: fn(char) -> bool) -> Self {
        let cursor = text.len();
        Self {
            text,
            cursor,
            anchor: cursor,
            dragging: false,
            last_input: Instant::now(),
            blink_pending: Rc::default(),
            scroll: Rc::default(),
            max_chars,
            accepts,
            composition: None,
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    fn selection(&self) -> Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    pub(crate) fn handle_key(&mut self, stroke: &Keystroke, cx: &mut App) -> bool {
        let command = stroke.modifiers.control || stroke.modifiers.platform;
        let by_word = if cfg!(target_os = "macos") {
            stroke.modifiers.alt && !command
        } else {
            stroke.modifiers.control && !stroke.modifiers.alt && !stroke.modifiers.platform
        };
        let extend = stroke.modifiers.shift;
        let selected = self.selection();
        let previous = if by_word {
            words::previous(&self.text, self.cursor)
        } else {
            self.text[..self.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(index, _)| index)
        };
        let next = if by_word {
            words::next(&self.text, self.cursor)
        } else {
            self.text[self.cursor..]
                .chars()
                .next()
                .map_or(self.cursor, |ch| self.cursor + ch.len_utf8())
        };
        match stroke.key.as_str() {
            "a" if command => self.select_all(),
            "c" | "x" if command => {
                if !selected.is_empty() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                        self.text[selected.clone()].to_owned(),
                    ));
                    if stroke.key == "x" {
                        self.replace(selected, "");
                    }
                }
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace(selected, &text);
                }
            }
            "left" => self.move_to(
                if !by_word && !extend && !selected.is_empty() {
                    selected.start
                } else {
                    previous
                },
                extend,
            ),
            "right" => self.move_to(
                if !by_word && !extend && !selected.is_empty() {
                    selected.end
                } else {
                    next
                },
                extend,
            ),
            "home" => self.move_to(0, extend),
            "end" => self.move_to(self.text.len(), extend),
            "backspace" => {
                self.replace(
                    if selected.is_empty() {
                        previous..self.cursor
                    } else {
                        selected
                    },
                    "",
                );
            }
            "delete" => {
                self.replace(
                    if selected.is_empty() {
                        self.cursor..next
                    } else {
                        selected
                    },
                    "",
                );
            }
            _ if !command && !stroke.modifiers.alt && self.composition.is_none() => {
                let Some(text) = &stroke.key_char else {
                    return false;
                };
                if text.chars().all(char::is_control) {
                    return false;
                }
                self.replace(selected, text);
            }
            _ => return false,
        }
        true
    }

    fn select_all(&mut self) {
        self.anchor = 0;
        self.move_to(self.text.len(), true);
    }

    fn select_word(&mut self, index: usize) {
        let word = words::at(
            &self.text,
            self.text.floor_char_boundary(index.min(self.text.len())),
        );
        self.anchor = word.start;
        self.move_to(word.end, true);
    }

    fn move_to(&mut self, cursor: usize, extend: bool) {
        if !self.text.is_char_boundary(cursor) {
            return;
        }
        self.composition = None;
        self.cursor = cursor;
        if !extend {
            self.anchor = cursor;
        }
        self.last_input = Instant::now();
    }

    fn replace(&mut self, range: Range<usize>, text: &str) -> bool {
        let original_input_empty = text.is_empty();
        let retained =
            self.text[..range.start].chars().count() + self.text[range.end..].chars().count();
        let text: String = text
            .chars()
            .filter(|ch| (self.accepts)(*ch) && !ch.is_control())
            .take(self.max_chars.saturating_sub(retained))
            .collect();
        if text.is_empty() && !original_input_empty {
            return false;
        }
        let cursor = range.start + text.len();
        self.text.replace_range(range, &text);
        self.move_to(cursor, false);
        true
    }

    pub(crate) fn element<V: 'static>(
        &self,
        identity: (&'static str, &'static str),
        focus: &FocusHandle,
        enabled: bool,
        window: &Window,
        cx: &mut Context<V>,
        state: impl Fn(&mut V) -> Option<&mut Self> + Clone + 'static,
    ) -> Stateful<Div> {
        let (id, label) = identity;
        let focused = enabled && focus.is_focused(window);
        let elapsed = self.last_input.elapsed();
        if focused && !self.blink_pending.replace(true) {
            let pending = Rc::clone(&self.blink_pending);
            let delay = BLINK_INTERVAL
                - Duration::from_millis((elapsed.as_millis() % BLINK_INTERVAL.as_millis()) as u64);
            cx.spawn(async move |entity, cx| {
                cx.background_executor().timer(delay).await;
                pending.set(false);
                let _ = entity.update(cx, |_, cx| cx.notify());
            })
            .detach();
        }
        let show_caret =
            focused && (elapsed.as_millis() / BLINK_INTERVAL.as_millis()).is_multiple_of(2);
        let field_layout = Rc::new(RefCell::new(None::<Layout>));
        let prepared = Rc::clone(&field_layout);
        let painted = Rc::clone(&field_layout);
        let text = gpui::SharedString::from(self.text.clone());
        let cursor = self.cursor;
        let selection = self.selection();
        let marked = self.composition.as_ref().map(|mark| mark.range.clone());
        let scroll = Rc::clone(&self.scroll);
        let entity = cx.weak_entity();
        let read_state = state.clone();
        let drag_focus = focus.clone();
        let input_canvas = canvas(
            move |bounds, window, _| {
                let style = window.text_style();
                let run = style.to_run(text.len());
                let line = window
                    .text_system()
                    .shape_line(text, TYPE_CONTROL, &[run], None);
                let offset = if focused {
                    let caret = line.x_for_index(cursor);
                    let available = (bounds.size.width - px(2.)).max(px(0.));
                    scroll.get().clamp((caret - available).max(px(0.)), caret)
                } else {
                    px(0.)
                };
                scroll.set(offset);
                *prepared.borrow_mut() = Some(Layout {
                    bounds,
                    line,
                    scroll: offset,
                });
            },
            move |_, (), window, cx| {
                if let Some(layout) = painted.borrow().as_ref() {
                    paint(layout, focused, show_caret, cursor, selection, window, cx);
                    if let Some(marked) = marked.filter(|_| focused) {
                        paint_marked(layout, marked, window);
                    }
                }
                if focused {
                    window.handle_input(
                        &drag_focus,
                        native::Handler::new(
                            entity.clone(),
                            read_state.clone(),
                            drag_focus.clone(),
                            Rc::clone(&painted),
                        ),
                        cx,
                    );
                    let moved = entity.clone();
                    let read_move = read_state.clone();
                    let drag_layout = Rc::clone(&painted);
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture || !drag_focus.is_focused(window) {
                            return;
                        }
                        let Some(index) = drag_layout
                            .borrow()
                            .as_ref()
                            .map(|layout| layout.index_at(event.position.x))
                        else {
                            return;
                        };
                        let _ = moved.update(cx, |view, cx| {
                            let Some(input) = read_move(view).filter(|input| input.dragging) else {
                                return;
                            };
                            if event.pressed_button == Some(MouseButton::Left) {
                                input.move_to(index, true);
                                cx.notify();
                                cx.stop_propagation();
                            } else {
                                input.dragging = false;
                            }
                        });
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                            let _ = entity.update(cx, |view, _| {
                                if let Some(input) = read_state(view) {
                                    input.dragging = false;
                                }
                            });
                        }
                    });
                }
            },
        )
        .w_full()
        .h(px(20.));
        let mouse_focus = focus.clone();
        focus_text_field(field_frame(id), focus, label, self.text.clone(), enabled)
            .cursor_text()
            .child(input_canvas)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &gpui::MouseDownEvent, window, cx| {
                    if !enabled {
                        return;
                    }
                    let Some(input) = state(view) else {
                        return;
                    };
                    mouse_focus.focus(window, cx);
                    let layout = field_layout.borrow();
                    match event.click_count {
                        2 => {
                            input.select_word(layout.as_ref().map_or(input.text.len(), |layout| {
                                layout.glyph_at(event.position.x)
                            }))
                        }
                        3.. => input.select_all(),
                        _ => {
                            let index = layout.as_ref().map_or(input.text.len(), |layout| {
                                layout.index_at(event.position.x)
                            });
                            input.move_to(index, event.modifiers.shift);
                        }
                    }
                    input.dragging = true;
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
    }
}

fn paint(
    layout: &Layout,
    focused: bool,
    show_caret: bool,
    cursor: usize,
    selected: Range<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = layout.bounds.origin - point(layout.scroll, px(0.));
    let x = |index| origin.x + layout.line.x_for_index(index);
    window.with_content_mask(
        Some(ContentMask {
            bounds: layout.bounds,
        }),
        |window| {
            if focused && !selected.is_empty() {
                let (start, end) = (x(selected.start), x(selected.end));
                window.paint_quad(fill(
                    Bounds::new(
                        point(start.min(end), origin.y),
                        size((end - start).abs(), layout.bounds.size.height),
                    ),
                    SELECTED,
                ));
            }
            if let Err(error) = layout.line.paint(
                origin,
                layout.bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            ) {
                steelgum_platform::log::error(format_args!(
                    "Could not draw an input field: {}",
                    ErrorChain(error.as_ref())
                ));
            }
            if show_caret {
                window.paint_quad(fill(
                    Bounds::new(
                        point(x(cursor), origin.y + px(2.)),
                        size(px(1.), layout.bounds.size.height - px(4.)),
                    ),
                    FOCUS,
                ));
            }
        },
    );
}

fn paint_marked(layout: &Layout, marked: Range<usize>, window: &mut Window) {
    let start = layout.line.x_for_index(marked.start);
    let end = layout.line.x_for_index(marked.end);
    window.with_content_mask(
        Some(ContentMask {
            bounds: layout.bounds,
        }),
        |window| {
            window.paint_quad(fill(
                Bounds::new(
                    point(
                        layout.bounds.origin.x + start.min(end) - layout.scroll,
                        layout.bounds.bottom() - px(2.),
                    ),
                    size((end - start).abs(), px(1.)),
                ),
                FOCUS,
            ));
        },
    );
}

#[cfg(test)]
mod tests;

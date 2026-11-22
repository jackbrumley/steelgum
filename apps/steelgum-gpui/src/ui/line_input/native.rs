use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, FocusHandle, InputHandler, Pixels, Point, UTF16Selection, WeakEntity, Window,
    point, px,
};

use super::{Layout, LineInput};

pub(super) struct Composition {
    pub(super) range: Range<usize>,
    replaced: String,
    selection: (usize, usize),
}

impl LineInput {
    fn native_range(&self, range: Option<Range<usize>>) -> Range<usize> {
        range
            .map(|range| from_utf16(&self.text, range))
            .or_else(|| self.composition.as_ref().map(|mark| mark.range.clone()))
            .unwrap_or_else(|| self.selection())
    }

    fn cancel_composition(&mut self, mark: Composition) {
        self.text.replace_range(mark.range, &mark.replaced);
        self.anchor = mark.selection.0;
        self.move_to(mark.selection.1, true);
    }

    fn commit_native(&mut self, range: Option<Range<usize>>, text: &str) {
        let range = self.native_range(range);
        let composition = self.composition.take();
        if let Some(mark) = composition.filter(|mark| mark.range == range) {
            // An empty commit cancels the preedit on Windows and Linux. Keep any
            // original selection if the IME cancels or the field rejects the result.
            if text.is_empty() || !self.replace(range, text) {
                self.cancel_composition(mark);
            }
        } else {
            self.replace(range, text);
        }
    }

    fn mark_native(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = self.native_range(range);
        let saved = self.composition.take();
        if text.is_empty() {
            if let Some(mark) = saved {
                self.cancel_composition(mark);
            }
            return;
        }
        let saved = saved.filter(|mark| mark.range == range);
        let new_mark = saved.is_none();
        let mut mark = saved.unwrap_or_else(|| Composition {
            range: range.clone(),
            replaced: self.text[range.clone()].to_owned(),
            selection: (self.anchor, self.cursor),
        });

        if self.replace(range.clone(), text) {
            mark.range = range.start..self.cursor;
            if let Some(selected) = selected {
                let relative = from_utf16(&self.text[mark.range.clone()], selected);
                self.anchor = mark.range.start + relative.start;
                self.cursor = mark.range.start + relative.end;
            }
        } else if new_mark {
            // A new preedit that the field entirely rejects has no marked text.
            return;
        }
        self.composition = Some(mark);
    }
}

fn offset_from_utf16(text: &str, offset: usize, round_up: bool) -> usize {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        if units == offset {
            return index;
        }
        units += character.len_utf16();
        if units > offset {
            return if round_up {
                index + character.len_utf8()
            } else {
                index
            };
        }
    }
    text.len()
}

pub(super) fn from_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = offset_from_utf16(text, range.start, false);
    if range.end <= range.start {
        return start..start;
    }
    start..offset_from_utf16(text, range.end, true)
}

pub(super) fn to_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    let start = text[..range.start].encode_utf16().count();
    start..start + text[range].encode_utf16().count()
}

pub(super) struct Handler<V, F> {
    entity: WeakEntity<V>,
    field: F,
    focus: FocusHandle,
    layout: Rc<RefCell<Option<Layout>>>,
}

impl<V: 'static, F: Fn(&mut V) -> Option<&mut LineInput>> Handler<V, F> {
    pub(super) fn new(
        entity: WeakEntity<V>,
        field: F,
        focus: FocusHandle,
        layout: Rc<RefCell<Option<Layout>>>,
    ) -> Self {
        Self {
            entity,
            field,
            focus,
            layout,
        }
    }

    fn read<R>(
        &self,
        window: &Window,
        cx: &mut App,
        read: impl FnOnce(&LineInput) -> R,
    ) -> Option<R> {
        if !self.focus.is_focused(window) {
            return None;
        }
        self.entity
            .update(cx, |view, _| (self.field)(view).map(|input| read(input)))
            .ok()
            .flatten()
    }

    fn edit(&self, window: &Window, cx: &mut App, edit: impl FnOnce(&mut LineInput)) {
        if self.focus.is_focused(window) {
            let _ = self.entity.update(cx, |view, cx| {
                if let Some(input) = (self.field)(view) {
                    edit(input);
                    cx.notify();
                }
            });
        }
    }
}

impl<V: 'static, F: Fn(&mut V) -> Option<&mut LineInput> + 'static> InputHandler for Handler<V, F> {
    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        self.read(window, cx, |input| UTF16Selection {
            range: to_utf16(&input.text, input.selection()),
            reversed: input.cursor < input.anchor,
        })
    }

    fn marked_text_range(&mut self, window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.read(window, cx, |input| {
            input
                .composition
                .as_ref()
                .map(|mark| to_utf16(&input.text, mark.range.clone()))
        })
        .flatten()
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.read(window, cx, |input| {
            let range = from_utf16(&input.text, range);
            *adjusted = Some(to_utf16(&input.text, range.clone()));
            input.text[range].to_owned()
        })
    }

    fn replace_text_in_range(
        &mut self,
        replacement: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.edit(window, cx, |input| input.commit_native(replacement, text));
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        replacement: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.edit(window, cx, |input| {
            input.mark_native(replacement, text, selected)
        });
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.edit(window, cx, |input| input.composition = None);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let range = self.read(window, cx, |input| from_utf16(&input.text, range))?;
        let layout = self.layout.borrow();
        let layout = layout.as_ref()?;
        let x = |index| {
            (layout.bounds.left() + layout.line.x_for_index(index) - layout.scroll)
                .clamp(layout.bounds.left(), layout.bounds.right())
        };
        let (start, end) = (x(range.start), x(range.end));
        Some(Bounds::from_corners(
            point(start.min(end), layout.bounds.top()),
            point(start.max(end).max(start + px(1.)), layout.bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        let layout = self.layout.borrow();
        let layout = layout.as_ref()?;
        if !layout.bounds.contains(&position) {
            return None;
        }
        let index = layout.index_at(position.x);
        self.read(window, cx, |input| {
            input.text[..input.text.floor_char_boundary(index.min(input.text.len()))]
                .encode_utf16()
                .count()
        })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut App) {
        self.edit(window, cx, |input| {
            let range = from_utf16(&input.text, range);
            input.anchor = range.start;
            input.cursor = range.end;
            input.last_input = std::time::Instant::now();
        });
    }

    fn element_bounds(&mut self, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        self.layout.borrow().as_ref().map(|layout| layout.bounds)
    }

    fn text_length_utf16(&mut self, window: &mut Window, cx: &mut App) -> Option<usize> {
        self.read(window, cx, |input| input.text.encode_utf16().count())
    }

    fn accepts_text_input(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.read(window, cx, |_| ()).is_some()
    }

    fn prefers_ime_for_printable_keys(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.accepts_text_input(window, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_text_can_be_replaced_and_committed_at_utf16_offsets() {
        let mut input = LineInput::new("a🚪b".to_owned());
        input.mark_native(Some(1..3), "かな", Some(0..1));
        assert_eq!(input.text(), "aかなb");
        assert_eq!(to_utf16(input.text(), input.selection()), 1..2);
        let marked = input.composition.as_ref().unwrap().range.clone();
        assert_eq!(to_utf16(input.text(), marked), 1..3);

        input.mark_native(None, "かんじ", None);
        assert_eq!(input.text(), "aかんじb");
        input.commit_native(None, "漢字");
        assert_eq!(input.text(), "a漢字b");
        assert_eq!(to_utf16(input.text(), input.selection()), 3..3);
        assert!(input.composition.is_none());
    }

    #[test]
    fn cancelling_or_rejecting_composition_restores_the_original_selection() {
        let mut input = LineInput::limited("red blue".to_owned(), 12, |ch| ch.is_ascii());
        input.move_to(3, false);
        input.move_to(0, true);
        input.mark_native(None, "aka", None);
        input.commit_native(None, "赤");
        assert_eq!(input.text(), "red blue");
        assert_eq!(input.selection(), 0..3);
        assert!(input.cursor < input.anchor);

        input.mark_native(None, "rouge", None);
        input.mark_native(None, "", None);
        assert_eq!(input.text(), "red blue");
        assert_eq!(input.selection(), 0..3);
        assert!(input.composition.is_none());
    }

    #[test]
    fn platform_ranges_inside_surrogates_expand_to_whole_scalars() {
        assert_eq!(from_utf16("a🚪b", 2..2), 1..1);
        assert_eq!(from_utf16("a🚪b", 2..3), 1..5);
        assert_eq!(from_utf16("a🚪b", 7..8), 6..6);
    }
}

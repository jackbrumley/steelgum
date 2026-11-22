use gpui::{Div, ElementId, Pixels, SharedString, Stateful, div, prelude::*};

use super::tokens::{
    BORDER, MUTED, SIDEBAR_CHILD_INDENT, SIDEBAR_GROUP_GAP, SIDEBAR_MARKER_INSET,
    SIDEBAR_ROW_HEIGHT, SIDEBAR_ROW_INSET, TYPE_CAPTION, TYPE_CONTROL, WEIGHT_HEADING,
};

pub(crate) fn sidebar_list() -> Div {
    div().flex().flex_col().text_size(TYPE_CONTROL)
}

pub(crate) fn sidebar_scroll_list(id: impl Into<ElementId>, max_height: Pixels) -> Stateful<Div> {
    sidebar_list().id(id).max_h(max_height).overflow_y_scroll()
}

pub(crate) fn sidebar_group(divided: bool) -> Div {
    sidebar_list()
        .flex_none()
        .gap(SIDEBAR_GROUP_GAP)
        .when(divided, |group| {
            group
                .pt(SIDEBAR_GROUP_GAP)
                .border_t_1()
                .border_color(BORDER)
        })
}

pub(crate) fn sidebar_children() -> Div {
    sidebar_list().ml(SIDEBAR_CHILD_INDENT)
}

fn sidebar_text(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .min_h(SIDEBAR_ROW_HEIGHT)
        .pl(SIDEBAR_ROW_INSET + SIDEBAR_MARKER_INSET)
        .pr(SIDEBAR_ROW_INSET)
        .child(div().min_w_0().w_full().child(text.into()))
}

pub(crate) fn sidebar_heading(text: impl Into<SharedString>) -> Div {
    sidebar_text(text)
        .text_size(TYPE_CONTROL)
        .font_weight(WEIGHT_HEADING)
}

pub(crate) fn sidebar_note(text: impl Into<SharedString>) -> Div {
    sidebar_text(text).text_size(TYPE_CAPTION).text_color(MUTED)
}

mod button;
mod field;
mod icon;
mod line_input;
mod selectable_text;
mod sidebar;
pub(crate) mod tokens;

pub(crate) use button::{
    action, create_action, danger_button, disabled_action, icon_button, pending_button,
    primary_button, sidebar_action, sidebar_command, sidebar_create_row, sidebar_folder_item,
    sidebar_item, sidebar_row, sidebar_run_command, sidebar_section, sidebar_subsection,
    text_tooltip,
};
pub(crate) use field::{field_frame, focus_text_field, search_field};
pub(crate) use icon::Icon;
pub(crate) use line_input::LineInput;
pub(crate) use selectable_text::TextSelection;
pub(crate) use sidebar::{
    sidebar_children, sidebar_group, sidebar_heading, sidebar_list, sidebar_note,
    sidebar_scroll_list,
};

use gpui::{Div, SharedString, Styled, div, prelude::*};
use tokens::{MUTED, TYPE_CAPTION};

pub(crate) fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(TYPE_CAPTION)
        .text_color(MUTED)
        .child(text.into())
}

#[cfg(all(test, target_os = "linux"))]
mod tests;

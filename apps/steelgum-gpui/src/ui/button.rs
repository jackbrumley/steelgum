use gpui::{
    AnyView, App, AppContext, Context, Div, ElementId, Render, SharedString, Stateful, Window, div,
    prelude::*,
};

use super::{Icon, tokens::*};

/// How visible a disabled control is.
const DISABLED_OPACITY: f32 = 0.45;

#[derive(Clone, Copy)]
enum Variant {
    Default,
    Primary,
    Quiet,
    Danger,
    Pending,
    /// A control that cannot run now; its tooltip says why.
    Disabled,
}

fn button(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    variant: Variant,
    selected: bool,
) -> Stateful<Div> {
    let (background, text, border, hover) = match variant {
        Variant::Default if selected => (SELECTED, ACCENT, BORDER, SELECTED),
        Variant::Default => (TOOLBAR, TEXT, BORDER, SELECTED),
        Variant::Primary => (ACCENT, ON_ACCENT, ACCENT, ACCENT_HOVER),
        Variant::Quiet if selected => (SELECTED, ACCENT, CLEAR, SELECTED),
        Variant::Quiet => (CLEAR, TEXT, CLEAR, CLEAR),
        Variant::Danger => (DANGER_SURFACE, DANGER_TEXT, DANGER_BORDER, DANGER_HOVER),
        Variant::Pending | Variant::Disabled => (TOOLBAR, MUTED, BORDER, TOOLBAR),
    };
    let inert = matches!(variant, Variant::Pending | Variant::Disabled);
    let quiet = matches!(variant, Variant::Quiet);
    div()
        .id(id)
        .tab_index(0)
        .role(gpui::accesskit::Role::Button)
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .min_h(CONTROL_HEIGHT)
        .px(SPACE_2)
        .py(SPACE_1)
        .rounded(RADIUS_CONTROL)
        .text_size(TYPE_CONTROL)
        .when(!inert, |button| button.cursor_pointer())
        .when(matches!(variant, Variant::Pending), |button| {
            button.tab_stop(false).aria_description("In progress")
        })
        // Faded as a whole, so it reads as unavailable next to its siblings.
        .when(matches!(variant, Variant::Disabled), |button| {
            button.tab_stop(false).opacity(DISABLED_OPACITY)
        })
        .bg(background)
        .text_color(text)
        .border_1()
        .border_color(border)
        .when(quiet, |button| button.border_0().justify_start())
        .focus_visible(move |style| {
            if quiet {
                style.underline()
            } else {
                style.border_color(FOCUS)
            }
        })
        .hover(move |style| {
            if quiet {
                style.text_color(ACCENT)
            } else {
                style.bg(hover)
            }
        })
        .child(content)
}

pub(crate) fn action(id: &'static str, content: impl IntoElement, selected: bool) -> Stateful<Div> {
    button(id, content, Variant::Default, selected)
}

pub(crate) fn primary_button(id: &'static str, content: impl IntoElement) -> Stateful<Div> {
    button(id, content, Variant::Primary, false)
}

pub(crate) fn danger_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label, Variant::Danger, false)
}

pub(crate) fn pending_button(id: &'static str, label: &'static str) -> Stateful<Div> {
    button(id, label, Variant::Pending, false)
}

/// A button that cannot run now: muted, with no hover, showing `reason`
/// as its tooltip. It takes no click handler.
pub(crate) fn disabled_action(
    id: &'static str,
    content: impl IntoElement,
    reason: impl Into<SharedString>,
) -> Stateful<Div> {
    let reason = reason.into();
    button(id, content, Variant::Disabled, false)
        .aria_description(reason.clone())
        .tooltip(text_tooltip(reason))
}

pub(crate) fn sidebar_action(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    button(id, content, Variant::Quiet, selected)
}

pub(crate) fn sidebar_row(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    compact_sidebar_button(id, content, selected).aria_toggled(if selected {
        gpui::accesskit::Toggled::True
    } else {
        gpui::accesskit::Toggled::False
    })
}

pub(crate) fn sidebar_item(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    sidebar_row(
        id,
        marked_sidebar_label(sidebar_bullet(), content),
        selected,
    )
}

/// A sidebar row with a fold marker. A marker click toggles the fold without
/// selecting the row.
pub(crate) fn sidebar_folder_item(
    id: impl Into<ElementId>,
    marker_id: impl Into<ElementId>,
    expanded: bool,
    content: impl IntoElement,
    selected: bool,
    on_toggle: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let marker = div()
        .id(marker_id)
        .cursor_pointer()
        .child(disclosure_icon(expanded).element(MUTED))
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            on_toggle(event, window, cx);
        });
    sidebar_row(id, marked_sidebar_label(marker, content), selected).aria_expanded(expanded)
}

pub(crate) fn sidebar_section(label: &'static str, expanded: bool) -> Stateful<Div> {
    sidebar_action(
        label,
        disclosure_icon(expanded).label(label, if expanded { ACCENT } else { TEXT }),
        expanded,
    )
    .w_full()
    .py_0()
    .px(SIDEBAR_ROW_INSET)
    .gap(SIDEBAR_ROW_INSET)
    .aria_expanded(expanded)
}

pub(crate) fn sidebar_subsection(
    id: impl Into<ElementId>,
    label: &'static str,
    expanded: bool,
) -> Stateful<Div> {
    let label = div().font_weight(WEIGHT_HEADING).child(label);
    compact_sidebar_button(
        id,
        marked_sidebar_label(disclosure_icon(expanded).element(MUTED), label),
        false,
    )
    .aria_expanded(expanded)
}

fn disclosure_icon(expanded: bool) -> Icon {
    if expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    }
}

pub(crate) fn sidebar_create_row(id: &'static str, label: &'static str) -> Stateful<Div> {
    compact_sidebar_button(
        id,
        marked_sidebar_label(Icon::Plus.element(ACCENT), label),
        false,
    )
    .aria_label(label)
    .text_color(ACCENT)
}

pub(crate) fn sidebar_command(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    compact_sidebar_button(
        id,
        marked_sidebar_label(sidebar_bullet(), content),
        selected,
    )
}

/// A sidebar command that runs something, such as a playtest: a play
/// marker in place of the bullet, so the row can show just the name.
pub(crate) fn sidebar_run_command(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    compact_sidebar_button(
        id,
        marked_sidebar_label(Icon::Play.element(MUTED), content),
        selected,
    )
}

fn sidebar_bullet() -> Div {
    div().size(SPACE_1).rounded_full().bg(MUTED)
}

fn marked_sidebar_label(marker: impl IntoElement, content: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .w_full()
        .min_w_0()
        .gap(SIDEBAR_MARKER_GAP)
        .child(
            div()
                .w(ICON_SIZE)
                .min_h(SIDEBAR_ROW_HEIGHT)
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(marker),
        )
        .child(div().min_w_0().flex_1().child(content))
}

fn compact_sidebar_button(
    id: impl Into<ElementId>,
    content: impl IntoElement,
    selected: bool,
) -> Stateful<Div> {
    sidebar_action(id, content, selected)
        .w_full()
        .min_h(SIDEBAR_ROW_HEIGHT)
        .px(SIDEBAR_ROW_INSET)
        .py_0()
}

pub(crate) fn create_action(id: &'static str, label: &'static str) -> Stateful<Div> {
    sidebar_action(id, Icon::Plus.label(label, ACCENT), false).text_color(ACCENT)
}

pub(crate) fn icon_button(
    id: &'static str,
    icon: Icon,
    label: &'static str,
    selected: bool,
    quiet: bool,
) -> Stateful<Div> {
    let variant = if quiet {
        Variant::Quiet
    } else {
        Variant::Default
    };
    let color = if selected {
        ACCENT
    } else if quiet {
        MUTED
    } else {
        TEXT
    };
    button(id, icon.element(color), variant, selected)
        .size(ICON_HITBOX)
        .p_0()
        .justify_center()
        .aria_label(label)
        .tooltip(text_tooltip(label))
}

pub(crate) fn text_tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |_, cx| cx.new(|_| TextTooltip(text.clone())).into()
}

struct TextTooltip(SharedString);

impl Render for TextTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(TOOLBAR)
            .text_color(TEXT)
            .text_size(TYPE_CAPTION)
            .border_1()
            .border_color(BORDER)
            .rounded(RADIUS_CONTROL)
            .px(SPACE_2)
            .py(SPACE_1)
            .child(self.0.clone())
    }
}

use gpui::{AnyElement, div, prelude::*, px};
use steelgum::project::{HudAnchor, ScreenDefinition, ScreenKind};

use super::ReviewWindow;
use crate::ui::tokens::{
    PREVIEW_BUTTON, PREVIEW_DIMMER, PREVIEW_SURFACE, PREVIEW_TEXT, SPACE_1, SPACE_2, SPACE_3,
    SPACE_4, SPACE_5, TYPE_CAPTION, TYPE_TITLE,
};

pub(super) fn preview(screen: &ScreenDefinition, workspace: &ReviewWindow) -> AnyElement {
    let container = div()
        .absolute()
        .inset_0()
        .block_mouse_except_scroll()
        .overflow_hidden();
    if screen.kind == ScreenKind::Hud {
        return container
            .children(HudAnchor::ALL.into_iter().map(|anchor| {
                let left = matches!(anchor, HudAnchor::TopLeft | HudAnchor::BottomLeft);
                let top = matches!(anchor, HudAnchor::TopLeft | HudAnchor::TopRight);
                div()
                    .absolute()
                    .flex()
                    .flex_col()
                    .gap(SPACE_1)
                    .when(left, |corner| corner.left(SPACE_3).items_start())
                    .when(!left, |corner| corner.right(SPACE_3).items_end())
                    .when(top, |corner| corner.top(SPACE_3))
                    .when(!top, |corner| corner.bottom(SPACE_3))
                    .children(
                        screen
                            .hud_labels
                            .iter()
                            .filter(|label| label.anchor == anchor)
                            .map(|label| {
                                let live =
                                    label.live_value(label.binding.as_ref().and_then(|binding| {
                                        workspace.live_hud_value(&binding.key)
                                    }));
                                div()
                                    .bg(PREVIEW_SURFACE)
                                    .text_color(PREVIEW_TEXT)
                                    .text_size(TYPE_CAPTION)
                                    .px(SPACE_2)
                                    .py(SPACE_1)
                                    .flex()
                                    .items_center()
                                    .gap(SPACE_2)
                                    .child(label.display_text(live).into_owned())
                                    .when(label.binding.is_some(), |row| {
                                        row.child(crate::ui::note(if live.is_some() {
                                            "Live"
                                        } else {
                                            "Sample"
                                        }))
                                    })
                            }),
                    )
            }))
            .into_any_element();
    }

    let buttons = screen.menu_buttons();
    container
        .bg(PREVIEW_DIMMER)
        .flex()
        .items_center()
        .justify_center()
        .p(SPACE_3)
        .child(
            div()
                .w_full()
                .max_w(px(320.))
                .bg(PREVIEW_SURFACE)
                .text_color(PREVIEW_TEXT)
                .flex()
                .flex_col()
                .items_center()
                .gap(SPACE_4)
                .p(SPACE_5)
                .child(
                    div()
                        .text_size(TYPE_TITLE)
                        .text_center()
                        .child(screen.title.clone()),
                )
                .children(buttons.iter().map(|button| {
                    div()
                        .w_full()
                        .text_center()
                        .bg(PREVIEW_BUTTON)
                        .py(SPACE_2)
                        .child(button.label.clone())
                })),
        )
        .into_any_element()
}

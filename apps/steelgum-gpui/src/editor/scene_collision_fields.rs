//! The collision fields of an object in the Properties form: one checkbox
//! per collision layer, in the order the scene writes them. An object can
//! block any of them or none, such as a ceiling that stops the camera but
//! lets the player jump through it.

use gpui::{Context, Div, div, prelude::*};
use steelgum::{CollisionLayer, CollisionLayers};

use super::Draft;
use crate::editor::ReviewWindow;
use crate::ui::tokens::{SPACE_1, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{action, note};

/// The element ID of each layer's checkbox.
fn checkbox_id(layer: CollisionLayer) -> &'static str {
    match layer {
        CollisionLayer::Movement => "blocks-movement",
        CollisionLayer::Bodies => "blocks-bodies",
        CollisionLayer::Camera => "blocks-camera",
        CollisionLayer::Projectiles => "blocks-projectiles",
    }
}

/// The layers an object blocks, as the read-only summary shows them.
pub(super) fn summary(layers: CollisionLayers) -> String {
    format!("Blocks · {layers}")
}

/// `layers` with `layer` switched on or off.
pub(super) fn toggled(layers: CollisionLayers, layer: CollisionLayer) -> CollisionLayers {
    if layers.contains(layer) {
        layers.without(layer)
    } else {
        layers.with(layer)
    }
}

impl ReviewWindow {
    pub(super) fn collision_fields(&self, draft: &Draft, cx: &mut Context<Self>) -> Div {
        let checkboxes = CollisionLayer::ALL.map(|layer| {
            let checked = draft.blocks.contains(layer);
            let mark = if checked { "[x]" } else { "[ ]" };
            div()
                .flex()
                .flex_col()
                .child(
                    action(
                        checkbox_id(layer),
                        format!("{mark} {}", layer.label()),
                        checked,
                    )
                    .role(gpui::accesskit::Role::CheckBox)
                    .aria_label(layer.label())
                    .aria_toggled(if checked {
                        gpui::accesskit::Toggled::True
                    } else {
                        gpui::accesskit::Toggled::False
                    })
                    .on_click(cx.listener(move |view, _, _, cx| {
                        if let Some(draft) = &mut view.definitions.authoring.draft {
                            draft.blocks = toggled(draft.blocks, layer);
                            cx.notify();
                        }
                    })),
                )
                .child(note(layer.description()))
        });
        div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(
                div()
                    .font_weight(WEIGHT_HEADING)
                    .text_size(TYPE_CONTROL)
                    .child("Blocks"),
            )
            .children(checkboxes)
    }
}

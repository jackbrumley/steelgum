//! A trigger's controls in the Properties form: lift a door, or activate a
//! mover when the player enters or interacts, and the target it acts on.

use gpui::{AnyElement, Context, Div, SharedString, div, prelude::*, px};
use steelgum::logic::Activation;

use super::Draft;
use crate::editor::{ReviewWindow, object_rename::object_label};
use crate::ui::tokens::SPACE_1;
use crate::ui::{action, sidebar_row};

/// What a trigger does, as the form offers it.
const MODES: [(Option<Activation>, &str); 3] = [
    (None, "Open door (lift)"),
    (Some(Activation::Enter), "Activate mover on enter"),
    (Some(Activation::Interact), "Activate mover on interact"),
];

impl ReviewWindow {
    /// The trigger toggle, its mode, its target picker and, for a door
    /// lift, the `lift` field.
    pub(super) fn trigger_controls(
        &self,
        draft: &Draft,
        lift: Div,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toggle = action(
            "toggle-trigger",
            if draft.trigger {
                "Remove trigger"
            } else {
                "Add trigger"
            },
            draft.trigger,
        )
        .on_click(cx.listener(|view, _, _, cx| {
            if let Some(draft) = &mut view.definitions.authoring.draft {
                draft.trigger = !draft.trigger;
                if draft.trigger {
                    draft.exit = None;
                    // The subject must be able to enter it.
                    draft.blocks = draft.blocks.without(steelgum::CollisionLayer::Movement);
                    draft.picking_target = draft.target.is_none();
                }
                cx.notify();
            }
        }));
        if !draft.trigger {
            return toggle.into_any_element();
        }
        let modes = div()
            .flex()
            .flex_wrap()
            .gap(SPACE_1)
            .children(MODES.iter().map(|(mode, label)| {
                let mode = *mode;
                sidebar_row(
                    SharedString::from(format!("trigger-mode-{label}")),
                    *label,
                    draft.activation == mode,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(draft) = &mut view.definitions.authoring.draft {
                        draft.activation = mode;
                        draft.target = None;
                        draft.picking_target = true;
                        cx.notify();
                    }
                }))
            }));
        let scene = self.project.review.after();
        let target = action(
            "select-door",
            draft.target.as_deref().map_or_else(
                || "Choose target".into(),
                |target| {
                    format!(
                        "Target · {}",
                        scene
                            .object(target)
                            .map_or_else(|| target.into(), object_label)
                    )
                },
            ),
            draft.picking_target,
        )
        .on_click(cx.listener(|view, _, _, cx| {
            if let Some(draft) = &mut view.definitions.authoring.draft {
                draft.picking_target = !draft.picking_target;
                cx.notify();
            }
        }));
        // A door lift needs a target that blocks movement and has no mover;
        // an activation needs a target with a mover.
        let candidates = scene.objects().iter().filter(|candidate| {
            candidate.id != draft.id
                && match draft.activation {
                    None => {
                        candidate
                            .blocks
                            .contains(steelgum::CollisionLayer::Movement)
                            && candidate.mover.is_none()
                    }
                    Some(_) => candidate.mover.is_some(),
                }
        });
        let picker = div()
            .id("door-targets")
            .max_h(px(100.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(candidates.map(|candidate| {
                let id = candidate.id.clone();
                sidebar_row(
                    SharedString::from(format!("door-{id}")),
                    object_label(candidate),
                    draft.target.as_ref() == Some(&id),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    if let Some(draft) = &mut view.definitions.authoring.draft {
                        draft.target = Some(id.clone());
                        draft.picking_target = false;
                        cx.notify();
                    }
                }))
            }));
        div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(toggle)
            .child(modes)
            .child(target)
            .when(draft.picking_target, |pane| pane.child(picker))
            .when(draft.activation.is_none(), |pane| pane.child(lift))
            .into_any_element()
    }
}

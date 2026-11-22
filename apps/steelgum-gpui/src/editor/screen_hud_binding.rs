use gpui::{Context, Div, Window, div, prelude::*};
use steelgum::project::HudValue;

use super::ReviewWindow;
use super::draft::{HudBindingDraft, HudSampleKind, ScreenDraft};
use crate::ui::tokens::SPACE_2;
use crate::ui::{LineInput, action, note};

impl ReviewWindow {
    pub(super) fn hud_binding_panel(
        &self,
        draft: &ScreenDraft,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let binding = draft.labels[index].binding.as_ref();
        let bound = binding.is_some();
        let active = !self.definitions.writing;
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(
                action(
                    "toggle-hud-binding",
                    if bound {
                        "Remove Value Binding"
                    } else {
                        "Bind Value"
                    },
                    false,
                )
                .on_click(cx.listener(move |view, _, window, cx| {
                    if let Some(draft) = view.editable_screen_draft()
                        && let Some(label) = draft.labels.get_mut(index)
                    {
                        if label.binding.take().is_some() {
                            draft.label_focus.focus(window, cx);
                        } else {
                            label.binding =
                                Some(HudBindingDraft::new(String::new(), HudValue::Integer(0)));
                            draft.binding_key_focus.focus(window, cx);
                        }
                        cx.notify();
                    }
                })),
            )
            .when_some(binding, |panel, binding| {
                panel
                    .child(note("Game value key"))
                    .child(binding.key.element(
                        ("hud-binding-key", "Game value key"),
                        &draft.binding_key_focus,
                        active,
                        window,
                        cx,
                        |view| Some(&mut view.editable_screen_draft()?.selected_hud_binding()?.key),
                    ))
                    .child(
                        div().flex().flex_wrap().gap(SPACE_2).children(
                            [
                                ("hud-sample-number", "Integer", HudSampleKind::Number),
                                ("hud-sample-bool", "Boolean", HudSampleKind::Boolean),
                                ("hud-sample-text", "Text", HudSampleKind::Text),
                            ]
                            .map(|(id, label, kind)| {
                                action(id, label, binding.kind == kind).on_click(cx.listener(
                                    move |view, _, window, cx| {
                                        if let Some(draft) = view.editable_screen_draft()
                                            && let Some(binding) = draft.selected_hud_binding()
                                            && binding.kind != kind
                                        {
                                            binding.kind = kind;
                                            binding.sample =
                                                LineInput::new(kind.initial().to_string());
                                            draft.binding_sample_focus.focus(window, cx);
                                            cx.notify();
                                        }
                                    },
                                ))
                            }),
                        ),
                    )
                    .child(note("Preview sample"))
                    .child(binding.sample.element(
                        ("hud-binding-sample", "Preview sample"),
                        &draft.binding_sample_focus,
                        active,
                        window,
                        cx,
                        |view| {
                            Some(&mut view.editable_screen_draft()?.selected_hud_binding()?.sample)
                        },
                    ))
            })
    }
}

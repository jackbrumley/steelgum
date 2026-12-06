use gpui::{
    AnyElement, Context, Div, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*,
};
use steelgum::identity::Uuid;
use steelgum::project::{
    HudAnchor, MAX_SCREEN_ELEMENTS, ScreenButtonDefinition, ScreenDefinition, ScreenKind,
    save_screen,
};

use super::super::{ReviewWindow, Tool};
use crate::ui::tokens::{ERROR, SPACE_2};
use crate::ui::{LineInput, action, create_action, note, primary_button, sidebar_row};
use steelgum_platform::error_chain::ErrorChain;

#[path = "screen_draft.rs"]
mod draft;
pub(super) use draft::ScreenDraft;
#[path = "screen_hud_binding.rs"]
mod hud_binding;

#[derive(Clone, PartialEq, Eq)]
enum Binding {
    None,
    Action(String),
    /// The UUID of the menu screen the button opens.
    Screen(Uuid),
}

impl Binding {
    fn from_button(button: &ScreenButtonDefinition) -> Self {
        if let Some(action) = &button.action {
            Self::Action(action.clone())
        } else if let Some(target) = button.target_screen {
            Self::Screen(target)
        } else {
            Self::None
        }
    }

    fn apply(&self, button: &mut ScreenButtonDefinition) {
        button.action = match self {
            Self::Action(id) => Some(id.clone()),
            _ => None,
        };
        button.target_screen = match self {
            Self::Screen(uuid) => Some(*uuid),
            _ => None,
        };
    }
}

impl ReviewWindow {
    pub(super) fn custom_screen_properties(
        &self,
        screen: &ScreenDefinition,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let draft = self
            .definitions
            .screen_draft
            .as_ref()
            .filter(|draft| draft.original.id == screen.id);
        let Some(draft) = draft else {
            return self.screen_summary(screen, cx);
        };
        let is_menu = draft.kind == ScreenKind::Menu;
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(self.screen_field(true, &draft.title, &draft.title_focus, window, cx))
            .child(
                div().flex().gap(SPACE_2).children(
                    [
                        (ScreenKind::Menu, "Menu", "screen-kind-menu"),
                        (ScreenKind::Hud, "HUD", "screen-kind-hud"),
                    ]
                    .map(|(kind, label, id)| {
                        action(id, label, draft.kind == kind).on_click(cx.listener(
                            move |view, _, window, cx| {
                                if let Some(draft) = view.editable_screen_draft() {
                                    draft.kind = kind;
                                    draft.selected = None;
                                    view.workspace_focus.focus(window, cx);
                                    cx.notify();
                                }
                            },
                        ))
                    }),
                ),
            )
            .child(note(if is_menu {
                "Buttons in keyboard focus order"
            } else {
                "HUD labels"
            }))
            .children(
                match draft.kind {
                    ScreenKind::Menu => draft
                        .buttons
                        .iter()
                        .map(|(_, input)| input)
                        .collect::<Vec<_>>(),
                    ScreenKind::Hud => draft
                        .labels
                        .iter()
                        .map(|label| &label.text)
                        .collect::<Vec<_>>(),
                }
                .into_iter()
                .enumerate()
                .map(|(index, input)| {
                    sidebar_row(
                        SharedString::from(format!("screen-item-{index}")),
                        input.text().to_owned(),
                        draft.selected == Some(index),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        if let Some(draft) = view.editable_screen_draft() {
                            draft.selected = Some(index);
                            draft.label_focus.focus(window, cx);
                            cx.notify();
                        }
                    }))
                }),
            )
            .when(
                draft.element_count() < MAX_SCREEN_ELEMENTS && !self.definitions.writing,
                |panel| {
                    panel.child(
                        create_action(
                            "add-screen-item",
                            if is_menu {
                                "Add Button"
                            } else {
                                "Add HUD Label"
                            },
                        )
                        .on_click(cx.listener(|view, _, window, cx| {
                            if let Some(draft) = view.editable_screen_draft() {
                                draft.add_element();
                                draft.label_focus.focus(window, cx);
                                cx.notify();
                            }
                        })),
                    )
                },
            )
            .when_some(draft.selected, |panel, index| {
                panel.child(self.element_properties(draft, index, window, cx))
            })
            .when_some(draft.issue.as_ref(), |panel, issue| {
                panel.child(note(issue.clone()).text_color(ERROR))
            })
            .when_some(draft.binding_issue(), |panel, issue| {
                panel.child(note(issue).text_color(ERROR))
            })
            .when(self.definitions.writing, |panel| {
                panel.child(note("Saving screen…"))
            })
            .when(!self.definitions.writing, |panel| {
                panel
                    .when(
                        draft.has_changes() && draft.binding_issue().is_none(),
                        |panel| {
                            panel.child(primary_button("save-screen", "Save").on_click(
                                cx.listener(|view, _, _, cx| view.save_custom_screen(cx)),
                            ))
                        },
                    )
                    .child(
                        action("cancel-screen-edit", "Cancel", false).on_click(cx.listener(
                            |view, _, window, cx| {
                                view.definitions.screen_draft = None;
                                view.workspace_focus.focus(window, cx);
                                cx.notify();
                            },
                        )),
                    )
            })
            .into_any_element()
    }

    fn editable_screen_draft(&mut self) -> Option<&mut ScreenDraft> {
        if self.definitions.writing {
            return None;
        }
        self.definitions.screen_draft.as_mut()
    }

    fn screen_summary(&self, screen: &ScreenDefinition, cx: &mut Context<Self>) -> AnyElement {
        let screen_id = screen.clone();
        let buttons = &screen.buttons;
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(note(format!("Screen ID · {}", screen.id)))
            .when(screen.kind == ScreenKind::Menu, |panel| {
                panel
                    .child(note("Keyboard focus order"))
                    .children(buttons.iter().enumerate().map(|(index, button)| {
                        let binding = match Binding::from_button(button) {
                            Binding::Action(id) => self
                                .project
                                .manifest
                                .as_ref()
                                .and_then(|manifest| {
                                    manifest.screen_actions.iter().find(|item| item.id == id)
                                })
                                .map_or(id, |item| item.label.clone()),
                            Binding::Screen(uuid) => self
                                .screens()
                                .iter()
                                .find(|item| item.uuid == uuid)
                                .map_or_else(|| uuid.to_string(), |item| item.title.clone()),
                            Binding::None => "Unbound".to_owned(),
                        };
                        note(format!("{}. {} · {}", index + 1, button.label, binding))
                    }))
            })
            .when(screen.kind == ScreenKind::Hud, |panel| {
                panel
                    .child(note("HUD labels"))
                    .children(screen.hud_labels.iter().map(|item| {
                        let text = match item.binding.as_ref() {
                            Some(binding) => {
                                format!("{} · {} · {}", item.text, item.anchor.label(), binding.key)
                            }
                            None => format!("{} · {}", item.text, item.anchor.label()),
                        };
                        note(text)
                    }))
            })
            .when(
                self.project.source.is_some()
                    && self.tool == Some(Tool::Ui)
                    && !self.definitions.writing,
                |panel| {
                    panel.child(action("edit-screen", "Edit", false).on_click(cx.listener(
                        move |view, _, window, cx| {
                            let draft = ScreenDraft::new(screen_id.clone(), cx);
                            draft.title_focus.focus(window, cx);
                            view.definitions.screen_draft = Some(draft);
                            cx.notify();
                        },
                    )))
                },
            )
            .into_any_element()
    }

    fn screen_field(
        &self,
        title: bool,
        input: &LineInput,
        focus: &FocusHandle,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let identity = if title {
            ("screen-title", "Title")
        } else {
            ("screen-item-label", "Label")
        };
        div().child(note(identity.1)).child(input.element(
            identity,
            focus,
            !self.definitions.writing,
            window,
            cx,
            move |view| {
                let draft = view.editable_screen_draft()?;
                if title {
                    Some(&mut draft.title)
                } else {
                    draft.element_input()
                }
            },
        ))
    }

    fn element_properties(
        &self,
        draft: &ScreenDraft,
        index: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let input = match draft.kind {
            ScreenKind::Menu => &draft.buttons[index].1,
            ScreenKind::Hud => &draft.labels[index].text,
        };
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(self.screen_field(false, input, &draft.label_focus, window, cx))
            .when(draft.kind == ScreenKind::Menu, |panel| {
                let mut order = div().flex().gap(SPACE_2);
                for (available, id, label, offset) in [
                    (index > 0, "move-screen-item-up", "Move Up", -1),
                    (
                        index + 1 < draft.buttons.len(),
                        "move-screen-item-down",
                        "Move Down",
                        1,
                    ),
                ] {
                    if available {
                        order = order.child(action(id, label, false).on_click(cx.listener(
                            move |view, _, _, cx| {
                                if let Some(draft) = view.editable_screen_draft() {
                                    draft.move_button(offset);
                                    cx.notify();
                                }
                            },
                        )));
                    }
                }
                panel.child(order).child(self.screen_bindings(
                    &draft.buttons[index].0,
                    &draft.original.id,
                    cx,
                ))
            })
            .when(draft.kind == ScreenKind::Hud, |panel| {
                let anchor = draft.labels[index].anchor;
                panel
                    .child(note("Anchor"))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(SPACE_2)
                            .children(HudAnchor::ALL.map(|choice| {
                                sidebar_row(
                                    SharedString::from(choice.label()),
                                    choice.label(),
                                    anchor == choice,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        if let Some(draft) = view.editable_screen_draft()
                                            && let Some(index) = draft.selected
                                            && let Some(label) = draft.labels.get_mut(index)
                                        {
                                            label.anchor = choice;
                                            cx.notify();
                                        }
                                    },
                                ))
                            })),
                    )
                    .child(self.hud_binding_panel(draft, index, window, cx))
            })
            .child(
                action("remove-screen-item", "Remove", false).on_click(cx.listener(
                    |view, _, window, cx| {
                        if let Some(draft) = view.editable_screen_draft() {
                            draft.remove_element();
                            draft.title_focus.focus(window, cx);
                            cx.notify();
                        }
                    },
                )),
            )
    }

    fn screen_bindings(
        &self,
        button: &ScreenButtonDefinition,
        screen: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let active = Binding::from_button(button);
        let actions = self
            .project
            .manifest
            .as_ref()
            .into_iter()
            .flat_map(|manifest| &manifest.screen_actions)
            .map(|action| {
                (
                    format!("action-{}", action.id),
                    action.label.clone(),
                    Binding::Action(action.id.clone()),
                )
            });
        let destinations = self
            .screens()
            .iter()
            .filter(|target| target.id != screen && target.kind == ScreenKind::Menu)
            .map(|target| {
                (
                    format!("target-{}", target.id),
                    format!("Open {}", target.title),
                    Binding::Screen(target.uuid),
                )
            });
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(note("Button action or transition"))
            .children(
                std::iter::once(("unbound".into(), "Unbound".into(), Binding::None))
                    .chain(actions)
                    .chain(destinations)
                    .map(|(key, label, binding)| {
                        sidebar_row(SharedString::from(key), label, active == binding).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(draft) = view.editable_screen_draft()
                                    && let Some(index) = draft.selected
                                    && let Some((button, _)) = draft.buttons.get_mut(index)
                                {
                                    binding.apply(button);
                                    cx.notify();
                                }
                            }),
                        )
                    }),
            )
    }

    fn save_custom_screen(&mut self, cx: &mut Context<Self>) {
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        let Some(draft) = self.editable_screen_draft() else {
            return;
        };
        if draft.binding_issue().is_some() {
            return;
        }
        let expected = draft.original.clone();
        let screen = draft.value();
        if expected == screen {
            return;
        }
        self.definitions.writing = true;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let screen_to_save = screen.clone();
            let result = cx
                .background_executor()
                .spawn(async move { save_screen(&root, &expected, &screen_to_save) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                view.definitions.writing = false;
                match result {
                    Ok(receipt) => {
                        view.record_manifest_edit(
                            receipt,
                            format!("edit screen '{}'", screen.title),
                        );
                        if let Some(current) = view.project.manifest.as_mut().and_then(|manifest| {
                            manifest
                                .screens
                                .iter_mut()
                                .find(|item| item.id == screen.id)
                        }) {
                            *current = screen;
                        }
                        view.definitions.screen_draft = None;
                        view.refresh(cx);
                    }
                    Err(error) => {
                        if let Some(draft) = &mut view.definitions.screen_draft {
                            draft.issue = Some(ErrorChain(&error).to_string());
                        } else {
                            view.status = Some(ErrorChain(&error).to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::editor) fn handle_screen_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tool != Some(Tool::Ui) {
            return false;
        }
        let Some(draft) = self.editable_screen_draft() else {
            return false;
        };
        let binding_key = draft.binding_key_focus.is_focused(window);
        let binding_sample = draft.binding_sample_focus.is_focused(window);
        let input = if draft.title_focus.is_focused(window) {
            &mut draft.title
        } else if draft.label_focus.is_focused(window) {
            let Some(input) = draft.element_input() else {
                return false;
            };
            input
        } else if binding_key || binding_sample {
            let Some(binding) = draft.selected_hud_binding() else {
                return false;
            };
            if binding_key {
                &mut binding.key
            } else {
                &mut binding.sample
            }
        } else {
            return false;
        };
        match event.keystroke.key.as_str() {
            "escape" => {
                self.definitions.screen_draft = None;
                self.workspace_focus.focus(window, cx);
            }
            "enter" => self.save_custom_screen(cx),
            _ if input.handle_key(&event.keystroke, cx) => {}
            _ => return false,
        }
        cx.notify();
        true
    }
}

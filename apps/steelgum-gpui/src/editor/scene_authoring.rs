use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*, px,
};
use steelgum::{
    Behavior, SceneObject,
    scene_edit::{GroupEdit, ObjectProperties, SceneEdit, apply_scene_edit},
};

use crate::editor::{ReviewWindow, Tool, object_rename::object_label};
use crate::ui::tokens::{SPACE_1, SPACE_2, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, action, note, sidebar_row};
use crate::viewport::TransformCommit;
use steelgum::error_chain::ErrorChain;

#[path = "scene_exit_edit.rs"]
mod exit_edit;
#[path = "scene_property_fields.rs"]
mod property_fields;
#[path = "scene_history.rs"]
mod scene_history;
const FIELDS: [&str; 4] = [
    "Position (X, Y, Z)",
    "Size (X, Y, Z)",
    "Colour (hex)",
    "Door lift",
];

#[derive(Default)]
pub(super) struct Authoring {
    draft: Option<Draft>,
    history: scene_history::EditHistory,
}

impl Authoring {
    pub(super) fn has_unsaved_draft(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| {
            !draft
                .properties()
                .is_ok_and(|properties| properties == draft.original)
        })
    }
}

struct Draft {
    id: String,
    expected: String,
    original: ObjectProperties,
    fields: [LineInput; 4],
    focus: [FocusHandle; 4],
    solid: bool,
    trigger: bool,
    exit: Option<exit_edit::ExitDraft>,
    target: Option<String>,
    picking_target: bool,
    typed: property_fields::TypedFields,
    issue: Option<String>,
}

impl Draft {
    fn properties(&self) -> Result<ObjectProperties, String> {
        let center = parse_vector(self.fields[0].text())?;
        let size = parse_vector(self.fields[1].text())?;
        if size.iter().any(|value| *value <= 0.) {
            return Err("Size must be positive on all three axes.".into());
        }
        let text = self.fields[2].text().trim().trim_start_matches('#');
        let value = u32::from_str_radix(text, 16)
            .ok()
            .filter(|_| text.len() == 6)
            .ok_or("Enter a six-digit hex colour, such as #83a2ca.")?;
        let [_, r, g, b] = value.to_be_bytes();
        let behavior = if let Some(exit) = &self.exit {
            Some(exit.behavior()?)
        } else if self.trigger {
            let target = self
                .target
                .clone()
                .ok_or("Choose the door this trigger opens.")?;
            let lift = self.fields[3]
                .text()
                .trim()
                .parse::<f32>()
                .ok()
                .filter(|value| value.is_finite() && *value > 0.)
                .ok_or("Door lift must be a positive distance.")?;
            Some(Behavior::OpenDoorOnEnter { target, lift })
        } else {
            None
        };
        Ok(ObjectProperties {
            center,
            size,
            color: [r, g, b],
            solid: self.solid,
            behavior,
            properties: {
                let mut properties = self.original.properties.clone();
                self.typed.apply(&mut properties)?;
                properties
            },
        })
    }
}

pub(in crate::editor) fn parse_vector(text: &str) -> Result<[f32; 3], &'static str> {
    let values = text
        .split(',')
        .map(|value| value.trim().parse::<f32>())
        .collect::<Result<Vec<_>, _>>()
        .ok()
        .and_then(|values| <[f32; 3]>::try_from(values).ok())
        .filter(|values| values.iter().all(|value| value.is_finite()));
    values.ok_or("Enter three finite numbers separated by commas, such as 0, 1, 0.")
}

impl ReviewWindow {
    pub(in crate::editor) fn scene_authoring_panel(
        &self,
        object: &SceneObject,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editor = &self.definitions.authoring;
        let [x, y, z] = object.center;
        let [w, h, d] = object.size;
        let [r, g, b] = object.color;
        let base = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(note(format!("ID · {}", object.id)));
        let Some(draft) = editor.draft.as_ref().filter(|draft| {
            draft.id == object.id && !self.before && self.tool == Some(Tool::Objects)
        }) else {
            return base
                .child(note(format!("Position · {x}, {y}, {z}")))
                .child(note(format!("Size · {w}, {h}, {d}")))
                .child(note(format!("Colour · #{r:02x}{g:02x}{b:02x}")))
                .child(note(if object.solid {
                    "Collision · Solid"
                } else {
                    "Collision · Pass through"
                }))
                .child(self.typed_property_summary(object))
                .when_some(object.behavior.as_ref(), |pane, behavior| match behavior {
                    Behavior::OpenDoorOnEnter { target, lift } => {
                        pane.child(note(format!("On player enter · Open {target} by {lift}")))
                    }
                    Behavior::EnterScene { scene, arrival } => pane.child(note(format!(
                        "On player enter · {} · {arrival}",
                        scene.display()
                    ))),
                })
                .when(
                    !self.before && self.project.review.working_text().is_some(),
                    |pane| {
                        let id = object.id.clone();
                        let duplicate = object.id.clone();
                        pane.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(SPACE_1)
                                .child(
                                    action("edit-properties", "Edit Properties", false).on_click(
                                        cx.listener(move |view, _, window, cx| {
                                            view.begin_properties(&id, window, cx)
                                        }),
                                    ),
                                )
                                .child(action("duplicate-object", "Duplicate", false).on_click(
                                    cx.listener(move |view, _, _, cx| {
                                        view.queue_scene_edit(
                                            SceneEdit::Duplicate {
                                                id: duplicate.clone(),
                                            },
                                            cx,
                                        );
                                    }),
                                )),
                        )
                    },
                )
                .into_any_element();
        };
        let field = |index: usize, cx: &mut Context<Self>| {
            let input = &draft.fields[index];
            let focus = &draft.focus[index];
            let name = FIELDS[index];
            div()
                .flex()
                .flex_col()
                .gap(SPACE_1)
                .child(note(name))
                .child(
                    input
                        .element((name, name), focus, true, window, cx, move |view| {
                            view.definitions
                                .authoring
                                .draft
                                .as_mut()
                                .map(|draft| &mut draft.fields[index])
                        })
                        .on_key_down(cx.listener(move |view, event, window, cx| {
                            view.authoring_key(index, event, window, cx)
                        })),
                )
        };
        base.child(field(0, cx))
            .child(field(1, cx))
            .child(field(2, cx))
            .child(
                action(
                    "toggle-solid",
                    if draft.solid {
                        "Solid: On"
                    } else {
                        "Solid: Off"
                    },
                    draft.solid,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(draft) = &mut view.definitions.authoring.draft {
                        draft.solid = !draft.solid;
                        cx.notify();
                    }
                })),
            )
            .child(
                div()
                    .font_weight(WEIGHT_HEADING)
                    .text_size(TYPE_CONTROL)
                    .child("Behavior"),
            )
            .child(
                action(
                    "toggle-trigger",
                    if draft.trigger {
                        "On player enter → Open door"
                    } else {
                        "Add door trigger"
                    },
                    draft.trigger,
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    if let Some(draft) = &mut view.definitions.authoring.draft {
                        draft.trigger = !draft.trigger;
                        if draft.trigger {
                            draft.exit = None;
                            draft.solid = false;
                            draft.picking_target = draft.target.is_none();
                        }
                        cx.notify();
                    }
                })),
            )
            .when(draft.trigger, |pane| {
                pane.child(
                    action(
                        "select-door",
                        draft.target.as_deref().map_or_else(
                            || "Choose target door".into(),
                            |target| {
                                format!(
                                    "Target · {}",
                                    self.project
                                        .review
                                        .after()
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
                    })),
                )
                .when(draft.picking_target, |pane| {
                    pane.child(
                        div()
                            .id("door-targets")
                            .max_h(px(100.))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(
                                self.project
                                    .review
                                    .after()
                                    .objects()
                                    .iter()
                                    .filter(|candidate| candidate.solid && candidate.id != draft.id)
                                    .map(|candidate| {
                                        let id = candidate.id.clone();
                                        sidebar_row(
                                            SharedString::from(format!("door-{id}")),
                                            object_label(candidate),
                                            draft.target.as_ref() == Some(&id),
                                        )
                                        .on_click(
                                            cx.listener(move |view, _, _, cx| {
                                                if let Some(draft) =
                                                    &mut view.definitions.authoring.draft
                                                {
                                                    draft.target = Some(id.clone());
                                                    draft.picking_target = false;
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                    }),
                            ),
                    )
                })
                .child(field(3, cx))
            })
            .child(self.typed_property_fields(draft, window, cx))
            .child(self.scene_exit_controls(draft, cx))
            .when_some(draft.issue.as_deref(), |pane, issue| {
                pane.child(note(issue.to_owned()))
            })
            .child(
                div()
                    .flex()
                    .gap(SPACE_2)
                    .child(
                        action("apply-properties", "Apply", false)
                            .on_click(cx.listener(|view, _, _, cx| view.apply_properties(cx))),
                    )
                    .child(action("cancel-properties", "Cancel", false).on_click(
                        cx.listener(|view, _, window, cx| view.cancel_properties(window, cx)),
                    )),
            )
            .into_any_element()
    }

    fn begin_properties(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.before || self.definitions.writing || self.loading {
            return;
        }
        let Some((object, expected)) = self
            .project
            .review
            .after()
            .object(id)
            .zip(self.project.review.working_text())
        else {
            return;
        };
        let [x, y, z] = object.center;
        let [w, h, d] = object.size;
        let [r, g, b] = object.color;
        let (target, lift) = match &object.behavior {
            Some(Behavior::OpenDoorOnEnter { target, lift }) => (Some(target.clone()), *lift),
            _ => (None, 3.),
        };
        let focus = std::array::from_fn(|_| cx.focus_handle());
        focus[0].focus(window, cx);
        self.definitions.authoring.draft = Some(Draft {
            id: id.to_owned(),
            expected: expected.to_owned(),
            original: object.into(),
            fields: [
                format!("{x}, {y}, {z}"),
                format!("{w}, {h}, {d}"),
                format!("#{r:02x}{g:02x}{b:02x}"),
                lift.to_string(),
            ]
            .map(LineInput::new),
            focus,
            solid: object.solid,
            trigger: target.is_some(),
            exit: exit_edit::ExitDraft::from_behavior(object.behavior.as_ref()),
            target,
            picking_target: false,
            typed: property_fields::TypedFields::new(
                self.object_property_definitions(),
                object,
                cx,
            ),
            issue: None,
        });
        cx.notify();
    }

    fn authoring_key(
        &mut self,
        index: usize,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.definitions.writing {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.cancel_properties(window, cx),
            "enter" => self.apply_properties(cx),
            _ => {
                let Some(draft) = &mut self.definitions.authoring.draft else {
                    return;
                };
                if !draft.fields[index].handle_key(&event.keystroke, cx) {
                    return;
                }
                draft.issue = None;
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    fn cancel_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.definitions.writing {
            self.definitions.authoring.draft = None;
            self.workspace_focus.focus(window, cx);
            cx.notify();
        }
    }

    fn apply_properties(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.definitions.authoring.draft else {
            return;
        };
        let properties = match draft.properties() {
            Ok(properties) => properties,
            Err(issue) => {
                draft.issue = Some(issue);
                cx.notify();
                return;
            }
        };
        let id = draft.id.clone();
        let expected = draft.expected.clone();
        self.submit_scene_edit(
            SceneEdit::Properties { id, properties },
            Some(expected),
            None,
            cx,
        );
    }

    pub(in crate::editor) fn queue_scene_edit(&mut self, edit: SceneEdit, cx: &mut Context<Self>) {
        self.submit_scene_edit(edit, None, None, cx);
    }

    pub(in crate::editor) fn submit_scene_edit(
        &mut self,
        edit: SceneEdit,
        reviewed: Option<String>,
        commit: Option<TransformCommit>,
        cx: &mut Context<Self>,
    ) {
        if self.before || self.loading || self.definitions.writing {
            return;
        }
        let Some(((root, path), expected)) = self
            .project
            .source
            .clone()
            .zip(reviewed.or_else(|| self.project.review.working_text().map(str::to_owned)))
        else {
            return;
        };
        let verb = match &edit {
            SceneEdit::Rename { .. } => "rename",
            SceneEdit::AddBox { .. } => "add",
            SceneEdit::Delete { .. } => "delete",
            SceneEdit::Duplicate { .. } => "duplicate",
            SceneEdit::Properties { .. } if commit.is_some() => "transform",
            SceneEdit::Properties { .. } => "edit",
            SceneEdit::Group(_) => "group",
            SceneEdit::Material { .. } => "material",
        };
        let properties = matches!(edit, SceneEdit::Properties { .. });
        let creates = matches!(
            edit,
            SceneEdit::AddBox { .. }
                | SceneEdit::Duplicate { .. }
                | SceneEdit::Group(GroupEdit::Create { .. } | GroupEdit::Duplicate { .. })
        );
        let viewport_edit = commit.is_some();
        self.definitions.writing = true;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let receipt = apply_scene_edit(&root, &path, &expected, edit)?;
                    let refreshed = viewport_edit
                        .then(|| super::super::live_refresh::ProjectRefresh::read(&root, &path));
                    Ok::<_, steelgum::scene_edit::SceneEditError>((receipt, refreshed))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.definitions.writing = false;
                match result {
                    Ok((receipt, refreshed)) => {
                        if creates {
                            view.definitions.created_object = Some(receipt.object_id.clone());
                        }
                        if properties {
                            view.definitions.authoring.draft = None;
                        }
                        view.record_scene_edit(receipt, verb);
                        view.refresh(cx);
                        if let Some(refreshed) = refreshed {
                            view.apply_refresh(refreshed, cx);
                        }
                    }
                    Err(error) => {
                        if properties && let Some(draft) = &mut view.definitions.authoring.draft {
                            draft.issue = Some(ErrorChain(&error).to_string());
                        } else {
                            view.status = Some(ErrorChain(&error).to_string());
                        }
                    }
                }
                // Hold the released geometry until the saved review is ready.
                drop(commit);
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::editor) fn clear_scene_draft(&mut self) {
        self.definitions.authoring.draft = None;
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "scene_authoring_tests.rs"]
mod tests;

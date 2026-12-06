use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, Window, div, prelude::*};
use steelgum::{
    Behavior, SceneObject,
    interaction::Interactable,
    logic::{Activation, Mover},
    scene_edit::{GroupEdit, ObjectProperties, SceneEdit, apply_scene_edit},
};

use crate::editor::position_display::position_text;
use crate::editor::{ReviewWindow, Tool, object_rename::object_label};
use crate::ui::tokens::{SPACE_1, SPACE_2, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, action, note};
use crate::viewport::TransformCommit;
use steelgum_platform::error_chain::ErrorChain;

#[path = "scene_exit_edit.rs"]
mod exit_edit;
#[path = "scene_light_fields.rs"]
mod light_fields;
#[path = "scene_property_fields.rs"]
mod property_fields;
#[path = "scene_history.rs"]
mod scene_history;
#[path = "schema_form.rs"]
mod schema_form;
#[path = "scene_trigger_edit.rs"]
mod trigger_edit;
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
    /// How a trigger acts on its target: `None` lifts a door by the lift
    /// field, `Some` activates the target's mover.
    activation: Option<Activation>,
    exit: Option<exit_edit::ExitDraft>,
    target: Option<String>,
    picking_target: bool,
    typed: property_fields::TypedFields,
    /// The mover and interactable sections, generated from their schemas.
    forms: [schema_form::SchemaForm; schema_form::FORMS],
    light: light_fields::LightFields,
    issue: Option<String>,
}

const MOVER_FORM: usize = 0;
const INTERACTABLE_FORM: usize = 1;

impl Draft {
    /// The UUID of the target the draft names by label, in the scene the
    /// draft edits.
    fn target_uuid(&self, missing: &str) -> Result<steelgum::Uuid, String> {
        let label = self.target.as_deref().ok_or(missing)?;
        let scene = steelgum::Scene::from_json(&self.expected)
            .map_err(|error| steelgum_platform::error_chain::ErrorChain(&error).to_string())?;
        scene
            .uuid_of(label)
            .ok_or_else(|| format!("{label:?} is no longer in the scene."))
    }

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
        } else if self.trigger
            && let Some(on) = self.activation
        {
            let target = self.target_uuid("Choose the mover this trigger activates.")?;
            Some(Behavior::Activate { target, on })
        } else if self.trigger {
            let target = self.target_uuid("Choose the door this trigger opens.")?;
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
            mover: self.forms[MOVER_FORM].value::<Mover>()?,
            interactable: self.forms[INTERACTABLE_FORM].value::<Interactable>()?,
            light: self.light.light()?,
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
                .child(note(format!("Position · {}", position_text(object.center))))
                .child(note(format!("Size · {w}, {h}, {d}")))
                .child(note(format!("Colour · #{r:02x}{g:02x}{b:02x}")))
                .child(note(if object.solid {
                    "Collision · Solid"
                } else {
                    "Collision · Pass through"
                }))
                .child(self.typed_property_summary(object))
                .when_some(object.light.as_ref(), |pane, light| {
                    pane.child(note(light_fields::light_summary(light)))
                })
                .when_some(object.behavior.as_ref(), |pane, behavior| {
                    let named = |uuid: &steelgum::Uuid| {
                        let scene = self.project.review.after();
                        scene
                            .label_of(*uuid)
                            .map_or_else(|| uuid.to_string(), str::to_owned)
                    };
                    match behavior {
                        Behavior::OpenDoorOnEnter { target, lift } => pane.child(note(format!(
                            "On player enter · Open {} by {lift}",
                            named(target)
                        ))),
                        Behavior::EnterScene { scene, arrival } => pane.child(note(format!(
                            "On player enter · scene {scene} · arrival {arrival}"
                        ))),
                        Behavior::Activate { target, on } => pane.child(note(match on {
                            Activation::Enter => {
                                format!("On player enter · Activate {}", named(target))
                            }
                            Activation::Interact => {
                                format!("On interact · Activate {}", named(target))
                            }
                        })),
                    }
                })
                .when_some(object.mover.as_ref(), |pane, mover| {
                    pane.child(note(format!(
                        "Mover · {:?} along {:?} by {} m at {} m/s",
                        mover.kind, mover.axis, mover.distance, mover.speed
                    )))
                })
                .when_some(object.interactable.as_ref(), |pane, interactable| {
                    pane.child(note(format!(
                        "Interactable · {} · {} within {} m",
                        interactable.prompt, interactable.action, interactable.radius
                    )))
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
            .child(self.trigger_controls(draft, field(3, cx), cx))
            .child(self.schema_form_fields(MOVER_FORM, &draft.forms[MOVER_FORM], window, cx))
            .child(self.schema_form_fields(
                INTERACTABLE_FORM,
                &draft.forms[INTERACTABLE_FORM],
                window,
                cx,
            ))
            .child(self.typed_property_fields(draft, window, cx))
            .child(self.light_fields(draft, window, cx))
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
        // The draft names the target by label; the scene stores its UUID.
        let scene = self.project.review.after();
        let label = |uuid: &steelgum::Uuid| scene.label_of(*uuid).map(str::to_owned);
        let (target, lift, activation) = match &object.behavior {
            Some(Behavior::OpenDoorOnEnter { target, lift }) => (label(target), *lift, None),
            Some(Behavior::Activate { target, on }) => (label(target), 3., Some(*on)),
            Some(Behavior::EnterScene { .. }) | None => (None, 3., None),
        };
        let scenes = self
            .project
            .source
            .as_ref()
            .and_then(|(root, _)| steelgum::scene_links::SceneDirectory::load(root, &[]).ok());
        let forms = [
            schema_form::SchemaForm::new(
                "Mover",
                &Mover::schema(),
                object
                    .mover
                    .as_ref()
                    .and_then(|mover| serde_json::to_value(mover).ok()),
                cx,
            ),
            schema_form::SchemaForm::new(
                "Interactable",
                &Interactable::schema(),
                object
                    .interactable
                    .as_ref()
                    .and_then(|interactable| serde_json::to_value(interactable).ok()),
                cx,
            ),
        ];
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
            activation,
            exit: exit_edit::ExitDraft::from_behavior(object.behavior.as_ref(), scenes.as_ref()),
            target,
            picking_target: false,
            typed: property_fields::TypedFields::new(
                self.object_property_definitions(),
                object,
                cx,
            ),
            forms,
            light: light_fields::LightFields::new(object, cx),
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
            SceneEdit::Properties {
                id,
                properties: Box::new(properties),
            },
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
            SceneEdit::Environment(_) => "environment",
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

//! Typed object property fields in the Properties form.
//!
//! The project's `object_properties` declarations decide the controls: a text
//! field for numbers, one button per choice and a toggle for flags. Values are
//! checked against their declaration before the edit is saved, and Steelgum
//! checks them again when it writes the scene.

use std::collections::BTreeMap;

use gpui::{Context, Div, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*};
use steelgum::SceneObject;
use steelgum::object_properties::{PropertyDefinition, PropertyKind, PropertyValue};

use super::Draft;
use crate::editor::ReviewWindow;
use crate::ui::tokens::{SPACE_1, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, note, sidebar_row};

/// Number fields need static element IDs; projects rarely declare more.
const NUMBER_IDS: [&str; 16] = [
    "property-number-0",
    "property-number-1",
    "property-number-2",
    "property-number-3",
    "property-number-4",
    "property-number-5",
    "property-number-6",
    "property-number-7",
    "property-number-8",
    "property-number-9",
    "property-number-10",
    "property-number-11",
    "property-number-12",
    "property-number-13",
    "property-number-14",
    "property-number-15",
];

/// The draft values of every declared property for one object.
pub(super) struct TypedFields {
    fields: Vec<TypedField>,
}

struct TypedField {
    definition: PropertyDefinition,
    value: FieldValue,
}

enum FieldValue {
    /// An empty field leaves the property unset.
    Number {
        input: LineInput,
        focus: FocusHandle,
    },
    Choice(Option<String>),
    /// Off removes the property, which games read as false.
    Flag(bool),
}

impl TypedFields {
    pub(super) fn new<V>(
        definitions: &[PropertyDefinition],
        object: &SceneObject,
        cx: &mut Context<V>,
    ) -> Self {
        let fields = definitions
            .iter()
            .map(|definition| {
                let current = object.properties.get(&definition.id);
                let value = match &definition.kind {
                    PropertyKind::Number { .. } => FieldValue::Number {
                        input: LineInput::new(match current {
                            Some(PropertyValue::Number(number)) => number.to_string(),
                            _ => String::new(),
                        }),
                        focus: cx.focus_handle(),
                    },
                    PropertyKind::Choice { .. } => FieldValue::Choice(match current {
                        Some(PropertyValue::Text(choice)) => Some(choice.clone()),
                        _ => None,
                    }),
                    PropertyKind::Flag => {
                        FieldValue::Flag(matches!(current, Some(PropertyValue::Flag(true))))
                    }
                };
                TypedField {
                    definition: definition.clone(),
                    value,
                }
            })
            .collect();
        Self { fields }
    }

    /// Write the draft values over `properties`, keeping undeclared keys as
    /// they were so validation, not the form, reports them.
    pub(super) fn apply(
        &self,
        properties: &mut BTreeMap<String, PropertyValue>,
    ) -> Result<(), String> {
        for field in &self.fields {
            let id = field.definition.id.clone();
            let value = match (&field.value, &field.definition.kind) {
                (FieldValue::Number { input, .. }, PropertyKind::Number { min, max, .. }) => {
                    let text = input.text().trim();
                    if text.is_empty() {
                        None
                    } else {
                        let number = text
                            .parse::<f64>()
                            .ok()
                            .filter(|number| (*min..=*max).contains(number))
                            .ok_or_else(|| {
                                format!(
                                    "{} must be a number from {min} to {max}.",
                                    field.definition.label
                                )
                            })?;
                        Some(PropertyValue::Number(number))
                    }
                }
                (FieldValue::Choice(choice), _) => choice.clone().map(PropertyValue::Text),
                (FieldValue::Flag(set), _) => set.then_some(PropertyValue::Flag(true)),
                (FieldValue::Number { .. }, _) => None,
            };
            match value {
                Some(value) => properties.insert(id, value),
                None => properties.remove(&id),
            };
        }
        Ok(())
    }

    fn number_mut(&mut self, index: usize) -> Option<&mut LineInput> {
        match &mut self.fields.get_mut(index)?.value {
            FieldValue::Number { input, .. } => Some(input),
            _ => None,
        }
    }
}

impl ReviewWindow {
    /// The object's typed values, shown while it is not being edited.
    pub(super) fn typed_property_summary(&self, object: &SceneObject) -> Div {
        let definitions = self.object_property_definitions();
        div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .children(object.properties.iter().map(|(id, value)| {
                let label = definitions
                    .iter()
                    .find(|definition| &definition.id == id)
                    .map_or(id.as_str(), |definition| definition.label.as_str());
                let text = match value {
                    PropertyValue::Number(number) => number.to_string(),
                    PropertyValue::Text(text) => text.clone(),
                    PropertyValue::Flag(flag) => if *flag { "On" } else { "Off" }.to_owned(),
                };
                note(format!("{label} · {text}"))
            }))
    }

    pub(super) fn object_property_definitions(&self) -> &[PropertyDefinition] {
        self.project
            .manifest
            .as_ref()
            .map_or(&[], |manifest| manifest.object_properties.as_slice())
    }

    /// Controls for every declared property while the object is being edited.
    pub(super) fn typed_property_fields(
        &self,
        draft: &Draft,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let fields = &draft.typed.fields;
        let mut pane = div().flex().flex_col().gap(SPACE_1);
        if fields.is_empty() {
            return pane;
        }
        pane = pane.child(
            div()
                .font_weight(WEIGHT_HEADING)
                .text_size(TYPE_CONTROL)
                .child("Gameplay properties"),
        );
        let mut numbers = 0;
        for (index, field) in fields.iter().enumerate() {
            let definition = &field.definition;
            let mut label = definition.label.clone();
            if let PropertyKind::Number {
                unit: Some(unit), ..
            } = &definition.kind
            {
                label = format!("{label} ({unit})");
            }
            let mut entry = div().flex().flex_col().gap(SPACE_1).child(note(label));
            if !definition.description.is_empty() {
                entry = entry.child(note(definition.description.clone()));
            }
            entry = match &field.value {
                FieldValue::Number { input, focus } => {
                    let Some(identity) = NUMBER_IDS.get(numbers) else {
                        pane = pane.child(note(format!(
                            "{} is not shown: the form edits up to {} number properties. Use steelgum_edit_object.",
                            definition.label,
                            NUMBER_IDS.len()
                        )));
                        continue;
                    };
                    numbers += 1;
                    entry.child(
                        input
                            .element(
                                (identity, "Property value"),
                                focus,
                                true,
                                window,
                                cx,
                                move |view| {
                                    view.definitions
                                        .authoring
                                        .draft
                                        .as_mut()
                                        .and_then(|draft| draft.typed.number_mut(index))
                                },
                            )
                            .on_key_down(cx.listener(move |view, event, window, cx| {
                                view.typed_property_key(index, event, window, cx)
                            })),
                    )
                }
                FieldValue::Choice(selected) => {
                    let PropertyKind::Choice { choices } = &definition.kind else {
                        continue;
                    };
                    let options = std::iter::once(None).chain(choices.iter().map(Some));
                    entry.child(div().flex().flex_wrap().gap(SPACE_1).children(options.map(
                        |choice| {
                            let chosen = selected.as_ref() == choice;
                            let value = choice.cloned();
                            sidebar_row(
                                SharedString::from(format!(
                                    "property-{}-{}",
                                    definition.id,
                                    choice.map_or("none", String::as_str)
                                )),
                                choice.map_or("None", String::as_str).to_owned(),
                                chosen,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.set_typed_field(
                                        index,
                                        FieldValue::Choice(value.clone()),
                                        cx,
                                    );
                                },
                            ))
                        },
                    )))
                }
                FieldValue::Flag(set) => {
                    let set = *set;
                    entry.child(
                        sidebar_row(
                            SharedString::from(format!("property-{}", definition.id)),
                            if set { "On" } else { "Off" },
                            set,
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.set_typed_field(index, FieldValue::Flag(!set), cx);
                        })),
                    )
                }
            };
            pane = pane.child(entry);
        }
        pane
    }

    fn set_typed_field(&mut self, index: usize, value: FieldValue, cx: &mut Context<Self>) {
        if let Some(draft) = &mut self.definitions.authoring.draft
            && let Some(field) = draft.typed.fields.get_mut(index)
        {
            field.value = value;
            draft.issue = None;
            cx.notify();
        }
    }

    fn typed_property_key(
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
                let Some(input) = draft.typed.number_mut(index) else {
                    return;
                };
                if !input.handle_key(&event.keystroke, cx) {
                    return;
                }
                draft.issue = None;
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}

//! Properties form sections generated from an engine type's JSON Schema,
//! such as an object's `mover` and `interactable`.
//!
//! The schema decides the controls: a text field for numbers and strings,
//! one button per choice for enums, and an empty field for an optional value
//! that is unset. Values the form cannot edit, such as nested objects, keep
//! their current value; agents edit them through `steelgum_edit_scene`.
//! Steelgum validates the whole object again when the edit saves, and
//! reports each problem at its JSON Pointer.

use gpui::{Context, Div, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use steelgum_platform::error_chain::ErrorChain;

use crate::editor::ReviewWindow;
use crate::ui::tokens::{SPACE_1, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, note, sidebar_row};

/// Text fields need static element IDs; each form edits up to eight.
const FIELDS_PER_FORM: usize = 8;
const FIELD_IDS: [&str; 16] = [
    "schema-field-0",
    "schema-field-1",
    "schema-field-2",
    "schema-field-3",
    "schema-field-4",
    "schema-field-5",
    "schema-field-6",
    "schema-field-7",
    "schema-field-8",
    "schema-field-9",
    "schema-field-10",
    "schema-field-11",
    "schema-field-12",
    "schema-field-13",
    "schema-field-14",
    "schema-field-15",
];
/// The forms an object's Properties can show, in order.
pub(super) const FORMS: usize = FIELD_IDS.len() / FIELDS_PER_FORM;

/// One generated section: whether the object carries the value, and a
/// draft of each field.
pub(super) struct SchemaForm {
    title: &'static str,
    present: bool,
    fields: Vec<Field>,
    /// Values the form cannot edit, kept as they were.
    kept: Map<String, Value>,
}

struct Field {
    key: String,
    label: String,
    description: String,
    required: bool,
    control: Control,
}

enum Control {
    /// An empty field leaves an optional value unset.
    Number {
        input: LineInput,
        focus: FocusHandle,
    },
    Text {
        input: LineInput,
        focus: FocusHandle,
    },
    Choice {
        choices: Vec<String>,
        selected: Option<String>,
    },
}

/// What a schema property becomes in the form.
enum Shape {
    Number,
    Text,
    Choice(Vec<String>),
    /// Anything else, such as a nested object.
    Kept,
}

impl SchemaForm {
    /// A section for `schema`, filled from the object's current `value`.
    pub(super) fn new<V>(
        title: &'static str,
        schema: &Value,
        value: Option<Value>,
        cx: &mut Context<V>,
    ) -> Self {
        let present = value.is_some();
        let current = match value {
            Some(Value::Object(current)) => current,
            _ => Map::new(),
        };
        // A schema without a required list requires nothing.
        let required: Vec<&str> = match schema["required"].as_array() {
            Some(keys) => keys.iter().filter_map(Value::as_str).collect(),
            None => Vec::new(),
        };
        let mut fields = Vec::new();
        let mut kept = Map::new();
        let properties = schema["properties"].as_object().into_iter().flatten();
        for (key, property) in properties {
            let existing = current.get(key);
            let shape = shape(property);
            if matches!(shape, Shape::Kept) || fields.len() == FIELDS_PER_FORM {
                if let Some(existing) = existing {
                    kept.insert(key.clone(), existing.clone());
                }
                continue;
            }
            let text = match existing {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Number(number)) => number.to_string(),
                _ => String::new(),
            };
            let control = match shape {
                Shape::Number => Control::Number {
                    input: LineInput::new(text),
                    focus: cx.focus_handle(),
                },
                Shape::Text => Control::Text {
                    input: LineInput::new(text),
                    focus: cx.focus_handle(),
                },
                Shape::Choice(choices) => Control::Choice {
                    selected: choices.iter().find(|choice| **choice == text).cloned(),
                    choices,
                },
                Shape::Kept => continue,
            };
            fields.push(Field {
                key: key.clone(),
                label: label(key),
                description: match property["description"].as_str() {
                    Some(text) => text.replace('\n', " "),
                    None => String::new(),
                },
                required: required.contains(&key.as_str()),
                control,
            });
        }
        Self {
            title,
            present,
            fields,
            kept,
        }
    }

    /// The edited value, or `None` when the object should not carry one.
    pub(super) fn value<T: DeserializeOwned>(&self) -> Result<Option<T>, String> {
        if !self.present {
            return Ok(None);
        }
        let mut object = self.kept.clone();
        for field in &self.fields {
            let value = match &field.control {
                Control::Number { input, .. } => {
                    let text = input.text().trim();
                    if text.is_empty() {
                        None
                    } else {
                        let number = text
                            .parse::<f64>()
                            .ok()
                            .filter(|number| number.is_finite())
                            .ok_or_else(|| format!("{} must be a number.", field.label))?;
                        Some(Value::from(number))
                    }
                }
                Control::Text { input, .. } => {
                    let text = input.text().trim();
                    (!text.is_empty()).then(|| Value::from(text))
                }
                Control::Choice { selected, .. } => selected.clone().map(Value::from),
            };
            match value {
                Some(value) => {
                    object.insert(field.key.clone(), value);
                }
                None if field.required => {
                    return Err(format!("{} {} needs a value.", self.title, field.label));
                }
                None => {}
            }
        }
        serde_json::from_value(Value::Object(object))
            .map(Some)
            .map_err(|error| format!("{}: {}", self.title, ErrorChain(&error)))
    }

    fn input_mut(&mut self, field: usize) -> Option<&mut LineInput> {
        match &mut self.fields.get_mut(field)?.control {
            Control::Number { input, .. } | Control::Text { input, .. } => Some(input),
            Control::Choice { .. } => None,
        }
    }
}

/// The control for a property of an inlined schema
/// (`steelgum::json_schema::inline_schema`).
fn shape(property: &Value) -> Shape {
    if let Some(values) = property["enum"].as_array() {
        return strings(values.iter());
    }
    if let Some(options) = property["oneOf"].as_array() {
        return strings(options.iter().map(|option| &option["const"]));
    }
    let types: Vec<&str> = match &property["type"] {
        Value::String(kind) => vec![kind.as_str()],
        Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if types
        .iter()
        .any(|kind| matches!(*kind, "number" | "integer"))
    {
        Shape::Number
    } else if types.contains(&"string") {
        Shape::Text
    } else {
        Shape::Kept
    }
}

fn strings<'a>(values: impl Iterator<Item = &'a Value>) -> Shape {
    let choices: Option<Vec<String>> = values
        .map(|value| value.as_str().map(str::to_owned))
        .collect();
    choices.map_or(Shape::Kept, Shape::Choice)
}

/// `cone_degrees` reads as "Cone degrees".
fn label(key: &str) -> String {
    let spaced = key.replace('_', " ");
    let mut characters = spaced.chars();
    characters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(characters).collect()
    })
}

impl ReviewWindow {
    /// The controls of one generated form while the object is being edited.
    pub(super) fn schema_form_fields(
        &self,
        form: usize,
        draft_form: &SchemaForm,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let title = draft_form.title;
        let present = draft_form.present;
        let mut pane = div().flex().flex_col().gap(SPACE_1).child(
            div()
                .font_weight(WEIGHT_HEADING)
                .text_size(TYPE_CONTROL)
                .child(title),
        );
        pane = pane.child(
            sidebar_row(
                SharedString::from(format!("toggle-form-{form}")),
                if present {
                    format!("Remove {}", title.to_lowercase())
                } else {
                    format!("Add {}", title.to_lowercase())
                },
                present,
            )
            .on_click(cx.listener(move |view, _, _, cx| {
                if let Some(form) = view.schema_form_mut(form) {
                    form.present = !form.present;
                    cx.notify();
                }
            })),
        );
        if !present {
            return pane;
        }
        for (index, field) in draft_form.fields.iter().enumerate() {
            let mut entry = div()
                .flex()
                .flex_col()
                .gap(SPACE_1)
                .child(note(if field.required {
                    field.label.clone()
                } else {
                    format!("{} (optional)", field.label)
                }));
            if !field.description.is_empty() {
                entry = entry.child(note(field.description.clone()));
            }
            let identity = FIELD_IDS[form * FIELDS_PER_FORM + index];
            entry = match &field.control {
                Control::Number { input, focus } | Control::Text { input, focus } => entry.child(
                    input
                        .element((identity, identity), focus, true, window, cx, move |view| {
                            view.schema_form_mut(form)?.input_mut(index)
                        })
                        .on_key_down(cx.listener(move |view, event, window, cx| {
                            view.schema_form_key(form, index, event, window, cx)
                        })),
                ),
                Control::Choice { choices, selected } => entry.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(SPACE_1)
                        .children(choices.iter().map(|choice| {
                            let chosen = selected.as_ref() == Some(choice);
                            let value = choice.clone();
                            sidebar_row(
                                SharedString::from(format!("{identity}-{choice}")),
                                choice.clone(),
                                chosen,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.choose_schema_value(form, index, &value, cx);
                                },
                            ))
                        })),
                ),
            };
            pane = pane.child(entry);
        }
        pane
    }

    fn schema_form_mut(&mut self, form: usize) -> Option<&mut SchemaForm> {
        self.definitions
            .authoring
            .draft
            .as_mut()
            .and_then(|draft| draft.forms.get_mut(form))
    }

    fn choose_schema_value(
        &mut self,
        form: usize,
        index: usize,
        value: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(field) = self
            .schema_form_mut(form)
            .and_then(|form| form.fields.get_mut(index))
            && let Control::Choice { selected, .. } = &mut field.control
        {
            *selected = Some(value.to_owned());
            cx.notify();
        }
    }

    fn schema_form_key(
        &mut self,
        form: usize,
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
                let Some(input) = self
                    .schema_form_mut(form)
                    .and_then(|form| form.input_mut(index))
                else {
                    return;
                };
                if !input.handle_key(&event.keystroke, cx) {
                    return;
                }
                cx.notify();
            }
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_become_numbers_texts_choices_and_kept_values() {
        let mover = steelgum::logic::Mover::schema();
        let interactable = steelgum::interaction::Interactable::schema();
        let kind = |schema: &Value, key: &str| match shape(&schema["properties"][key]) {
            Shape::Number => "number".to_owned(),
            Shape::Text => "text".to_owned(),
            Shape::Choice(choices) => choices.join("|"),
            Shape::Kept => "kept".to_owned(),
        };
        assert_eq!(kind(&mover, "kind"), "door|lift|slider");
        assert_eq!(kind(&mover, "axis"), "x|y|z");
        assert_eq!(kind(&mover, "wait"), "number");
        assert_eq!(kind(&interactable, "prompt"), "text");
        assert_eq!(kind(&interactable, "requires"), "kept");
        assert_eq!(label("cone_degrees"), "Cone degrees");
    }
}

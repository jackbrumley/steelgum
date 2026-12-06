//! Typed gameplay properties on scene objects.
//!
//! A game declares the properties its objects can carry in `steelgum.json`,
//! such as a cover material or a resistance rating. Objects then carry values
//! in their `properties` map instead of encoding meaning in their IDs, so the
//! editor, MCP tools and validation can see and check them.

use std::collections::{BTreeMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{Scene, SceneObject, identity};

pub const MAX_OBJECT_PROPERTIES: usize = 64;
const MAX_LABEL_LENGTH: usize = 48;
const MAX_DESCRIPTION_LENGTH: usize = 240;
const MAX_TEXT_LENGTH: usize = 128;

/// A property value. Its kind must match the property's declaration.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PropertyValue {
    Flag(bool),
    Number(f64),
    Text(String),
}

/// One entry of `object_properties` in `steelgum.json`.
///
/// Unknown fields are rejected by `PropertyKind`, which receives every field
/// this struct does not name; serde cannot combine that with
/// `deny_unknown_fields` here.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct PropertyDefinition {
    pub id: String,
    pub label: String,
    /// What the property means to the game, for the editor and agents.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(flatten)]
    pub kind: PropertyKind,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PropertyKind {
    Number {
        min: f64,
        max: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<String>,
    },
    Choice {
        choices: Vec<String>,
    },
    Flag,
}

impl PropertyDefinition {
    /// A number from `min` to `max`.
    pub fn number(id: &str, label: &str, min: f64, max: f64) -> Self {
        Self::new(
            id,
            label,
            PropertyKind::Number {
                min,
                max,
                unit: None,
            },
        )
    }

    /// One of `choices`, each a stable ID.
    pub fn choice(id: &str, label: &str, choices: &[&str]) -> Self {
        let choices = choices.iter().map(|choice| (*choice).to_owned()).collect();
        Self::new(id, label, PropertyKind::Choice { choices })
    }

    /// True or false.
    pub fn flag(id: &str, label: &str) -> Self {
        Self::new(id, label, PropertyKind::Flag)
    }

    /// What the value means to the game, for the editor and agents.
    pub fn described(mut self, description: &str) -> Self {
        description.clone_into(&mut self.description);
        self
    }

    fn new(id: &str, label: &str, kind: PropertyKind) -> Self {
        Self {
            id: id.to_owned(),
            label: label.to_owned(),
            description: String::new(),
            kind,
        }
    }

    /// The JSON Schema of a value of this property, for forms and validation.
    pub fn value_schema(&self) -> Value {
        let mut schema = match &self.kind {
            PropertyKind::Number { min, max, .. } => {
                json!({"type": "number", "minimum": min, "maximum": max})
            }
            PropertyKind::Choice { choices } => json!({"type": "string", "enum": choices}),
            PropertyKind::Flag => json!({"type": "boolean"}),
        };
        schema["title"] = json!(self.label);
        if !self.description.is_empty() {
            schema["description"] = json!(self.description);
        }
        schema
    }
}

#[derive(Clone, Debug, Error, PartialEq)]
pub enum PropertyError {
    #[error("object_properties declares more than {MAX_OBJECT_PROPERTIES} properties")]
    TooMany,
    #[error(
        "object property {0:?} needs a stable ID, a label of 1 to {MAX_LABEL_LENGTH} characters and a description of at most {MAX_DESCRIPTION_LENGTH}"
    )]
    InvalidDefinition(String),
    #[error("object property {0:?} is declared twice")]
    Duplicate(String),
    #[error("number property {0:?} needs a finite min below its max")]
    InvalidRange(String),
    #[error("choice property {0:?} needs unique, valid choices")]
    InvalidChoices(String),
    #[error("{object:?} sets undeclared property {property:?}")]
    Undeclared { object: String, property: String },
    #[error("{object:?} sets {property:?} to {value}, but {expected}")]
    InvalidValue {
        object: String,
        property: String,
        value: String,
        expected: String,
    },
}

/// Check the declarations in `steelgum.json`.
pub fn validate_definitions(definitions: &[PropertyDefinition]) -> Result<(), PropertyError> {
    if definitions.len() > MAX_OBJECT_PROPERTIES {
        return Err(PropertyError::TooMany);
    }
    let mut seen = HashSet::new();
    for definition in definitions {
        let id = &definition.id;
        let label = definition.label.chars().count();
        if !identity::valid_label(id)
            || label == 0
            || label > MAX_LABEL_LENGTH
            || definition.description.chars().count() > MAX_DESCRIPTION_LENGTH
        {
            return Err(PropertyError::InvalidDefinition(id.clone()));
        }
        if !seen.insert(id) {
            return Err(PropertyError::Duplicate(id.clone()));
        }
        match &definition.kind {
            PropertyKind::Number { min, max, .. } => {
                if !(min.is_finite() && max.is_finite() && min < max) {
                    return Err(PropertyError::InvalidRange(id.clone()));
                }
            }
            PropertyKind::Choice { choices } => {
                let unique: HashSet<_> = choices.iter().collect();
                if choices.is_empty()
                    || unique.len() != choices.len()
                    || !choices.iter().all(|choice| identity::valid_label(choice))
                {
                    return Err(PropertyError::InvalidChoices(id.clone()));
                }
            }
            PropertyKind::Flag => {}
        }
    }
    Ok(())
}

/// Check one object's values against the declarations.
pub fn validate_object(
    definitions: &[PropertyDefinition],
    object: &SceneObject,
) -> Result<(), PropertyError> {
    validate_values(definitions, &object.id, &object.properties)
}

/// Check the values an object or group carries against the declarations.
pub fn validate_values(
    definitions: &[PropertyDefinition],
    owner: &str,
    properties: &BTreeMap<String, PropertyValue>,
) -> Result<(), PropertyError> {
    for (property, value) in properties {
        let definition = definitions
            .iter()
            .find(|definition| &definition.id == property)
            .ok_or_else(|| PropertyError::Undeclared {
                object: owner.to_owned(),
                property: property.clone(),
            })?;
        let expected = expected_value(&definition.kind, value).err();
        if let Some(expected) = expected {
            return Err(PropertyError::InvalidValue {
                object: owner.to_owned(),
                property: property.clone(),
                value: describe(value),
                expected,
            });
        }
    }
    Ok(())
}

/// Check one value against its declared kind, returning what was expected on a mismatch.
///
/// Scene objects and game-declared capture shot fields share this rule.
pub fn expected_value(kind: &PropertyKind, value: &PropertyValue) -> Result<(), String> {
    match (kind, value) {
        (PropertyKind::Number { min, max, .. }, PropertyValue::Number(number))
            if (*min..=*max).contains(number) =>
        {
            Ok(())
        }
        (PropertyKind::Number { min, max, .. }, _) => {
            Err(format!("it must be a number from {min} to {max}"))
        }
        (PropertyKind::Choice { choices }, PropertyValue::Text(text)) if choices.contains(text) => {
            Ok(())
        }
        (PropertyKind::Choice { choices }, _) => {
            Err(format!("it must be one of {}", choices.join(", ")))
        }
        (PropertyKind::Flag, PropertyValue::Flag(_)) => Ok(()),
        (PropertyKind::Flag, _) => Err("it must be true or false".to_owned()),
    }
}

/// Check every object and group in a scene against the declarations.
pub fn validate_scene(
    definitions: &[PropertyDefinition],
    scene: &Scene,
) -> Result<(), PropertyError> {
    scene
        .objects()
        .iter()
        .try_for_each(|object| validate_object(definitions, object))?;
    scene
        .groups()
        .iter()
        .try_for_each(|group| validate_values(definitions, &group.id, &group.properties))
}

/// The scene-level rules that need no declarations: valid keys and plain values.
pub(crate) fn well_formed(properties: &BTreeMap<String, PropertyValue>) -> bool {
    properties.len() <= MAX_OBJECT_PROPERTIES
        && properties.iter().all(|(key, value)| {
            identity::valid_label(key)
                && match value {
                    PropertyValue::Number(number) => number.is_finite(),
                    PropertyValue::Text(text) => {
                        !text.is_empty() && text.chars().count() <= MAX_TEXT_LENGTH
                    }
                    PropertyValue::Flag(_) => true,
                }
        })
}

pub fn describe(value: &PropertyValue) -> String {
    match value {
        PropertyValue::Flag(flag) => flag.to_string(),
        PropertyValue::Number(number) => number.to_string(),
        PropertyValue::Text(text) => format!("{text:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definitions() -> Vec<PropertyDefinition> {
        serde_json::from_str(
            r#"[
              {"id": "cover", "label": "Cover material", "kind": "choice", "choices": ["screen", "partition", "shield"]},
              {"id": "resistance", "label": "Resistance", "kind": "number", "min": 0.1, "max": 40, "unit": "rating"},
              {"id": "target", "label": "Practice target", "kind": "flag"}
            ]"#,
        )
        .unwrap()
    }

    fn object(properties: &str) -> SceneObject {
        serde_json::from_str(&format!(
            r#"{{"id":"panel","uuid":"01900000-0000-7000-8000-000000000001","center":[0,1,0],"size":[1,2,0.1],"color":[9,9,9],"blocks":["movement","camera","projectiles"],"properties":{properties}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn accepts_declared_values_of_the_right_kind() {
        let definitions = definitions();
        validate_definitions(&definitions).unwrap();
        validate_object(
            &definitions,
            &object(r#"{"cover":"shield","resistance":12,"target":true}"#),
        )
        .unwrap();
    }

    #[test]
    fn rejects_undeclared_out_of_range_and_wrong_kinds_by_name() {
        let definitions = definitions();
        for (properties, fragment) in [
            (r#"{"colour":"red"}"#, "undeclared property \"colour\""),
            (r#"{"resistance":90}"#, "number from 0.1 to 40"),
            (r#"{"cover":"glass"}"#, "one of screen, partition, shield"),
            (r#"{"target":"yes"}"#, "true or false"),
        ] {
            let error = validate_object(&definitions, &object(properties))
                .unwrap_err()
                .to_string();
            assert!(error.contains("\"panel\""), "{error}");
            assert!(error.contains(fragment), "{error}");
        }
    }

    #[test]
    fn rejects_bad_declarations() {
        let bad = |json: &str| {
            validate_definitions(&serde_json::from_str::<Vec<PropertyDefinition>>(json).unwrap())
                .unwrap_err()
        };
        assert_eq!(
            bad(r#"[{"id":"a","label":"A","kind":"flag"},{"id":"a","label":"B","kind":"flag"}]"#),
            PropertyError::Duplicate("a".into())
        );
        assert_eq!(
            bad(r#"[{"id":"r","label":"R","kind":"number","min":5,"max":1}]"#),
            PropertyError::InvalidRange("r".into())
        );
        assert_eq!(
            bad(r#"[{"id":"c","label":"C","kind":"choice","choices":[]}]"#),
            PropertyError::InvalidChoices("c".into())
        );
    }
}

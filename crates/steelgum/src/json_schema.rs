//! A JSON Schema validator for the keywords game data schemas need.
//!
//! It supports the structural and numeric keywords of draft 2020-12 and
//! local `$ref`s. A schema that uses any other keyword is rejected, so a
//! check is never silently skipped. `pattern` is unsupported because the
//! engine has no regular expression dependency; validate such rules in the
//! game's own check command.
//!
//! The identity keywords `x-steelgum-record` and `x-steelgum-ref` mark
//! records and references; [`identity`] checks and reads them.

pub mod identity;

use std::collections::HashSet;

use serde_json::{Map, Value};

/// Keywords that only describe a schema and never constrain a value.
const ANNOTATIONS: &[&str] = &[
    "$schema",
    "$id",
    "$comment",
    "$defs",
    "definitions",
    "title",
    "description",
    "default",
    "examples",
    "format",
    "deprecated",
    "readOnly",
    "writeOnly",
];

const SUPPORTED: &[&str] = &[
    "type",
    "enum",
    "const",
    "properties",
    "required",
    "additionalProperties",
    "propertyNames",
    "minProperties",
    "maxProperties",
    "items",
    "prefixItems",
    "minItems",
    "maxItems",
    "uniqueItems",
    "contains",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "minLength",
    "maxLength",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "$ref",
];

/// The most problems one check reports.
const MAX_PROBLEMS: usize = 20;
const MAX_DEPTH: usize = 64;

/// A problem at a JSON Pointer in the checked value.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub pointer: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let at = if self.pointer.is_empty() {
            "/"
        } else {
            &self.pointer
        };
        write!(formatter, "{at}: {}", self.message)
    }
}

/// The JSON Schema of a Rust type with every subschema written in place,
/// so it can sit inside another schema, such as one property of a tool's
/// input, and a form can read it without following references.
pub fn inline_schema<T: schemars::JsonSchema>() -> Value {
    let mut schema = schemars::generate::SchemaSettings::draft2020_12()
        .with(|settings| settings.inline_subschemas = true)
        .into_generator()
        .into_root_schema_for::<T>()
        .to_value();
    if let Some(object) = schema.as_object_mut() {
        object.remove("$schema");
    }
    schema
}

/// Check that a schema uses only supported keywords and resolvable `$ref`s.
pub fn check_schema(schema: &Value) -> Result<(), String> {
    fn walk(root: &Value, schema: &Value, at: &str, depth: usize) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(format!("{at}: the schema nests too deeply"));
        }
        let object = match schema {
            Value::Bool(_) => return Ok(()),
            Value::Object(object) => object,
            _ => return Err(format!("{at}: a schema must be an object or a boolean")),
        };
        identity::check_keywords(root, object, at)?;
        for (key, value) in object {
            let known = [SUPPORTED, ANNOTATIONS, identity::KEYWORDS]
                .iter()
                .any(|keywords| keywords.contains(&key.as_str()));
            if !known {
                return Err(format!(
                    "{at}: unsupported JSON Schema keyword {key:?}. Steelgum supports {}",
                    SUPPORTED.join(", ")
                ));
            }
            let child = format!("{at}/{key}");
            match key.as_str() {
                "properties" | "$defs" | "definitions" => {
                    for (name, schema) in value
                        .as_object()
                        .ok_or(format!("{child} must be an object"))?
                    {
                        walk(root, schema, &format!("{child}/{name}"), depth + 1)?;
                    }
                }
                "prefixItems" | "allOf" | "anyOf" | "oneOf" => {
                    for (index, schema) in value
                        .as_array()
                        .ok_or(format!("{child} must be an array"))?
                        .iter()
                        .enumerate()
                    {
                        walk(root, schema, &format!("{child}/{index}"), depth + 1)?;
                    }
                }
                "additionalProperties" | "propertyNames" | "items" | "contains" | "not" => {
                    walk(root, value, &child, depth + 1)?
                }
                "$ref" => {
                    resolve(
                        root,
                        value.as_str().ok_or(format!("{child} must be a string"))?,
                    )?;
                }
                _ => {}
            }
        }
        Ok(())
    }
    walk(schema, schema, "", 0)
}

/// A key as one JSON Pointer token.
fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn resolve<'a>(root: &'a Value, reference: &str) -> Result<&'a Value, String> {
    let pointer = reference.strip_prefix('#').ok_or_else(|| {
        format!("$ref {reference:?} must point inside the schema, starting with '#'")
    })?;
    root.pointer(pointer)
        .ok_or_else(|| format!("$ref {reference:?} does not resolve"))
}

/// Validate a value against a schema that passed [`check_schema`].
pub fn validate(schema: &Value, value: &Value) -> Result<(), Vec<Problem>> {
    let mut problems = Vec::new();
    Validator { root: schema }.check(schema, value, "", &mut problems, 0);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems)
    }
}

struct Validator<'a> {
    root: &'a Value,
}

impl Validator<'_> {
    fn passes(&self, schema: &Value, value: &Value, depth: usize) -> bool {
        let mut problems = Vec::new();
        self.check(schema, value, "", &mut problems, depth);
        problems.is_empty()
    }

    fn check(
        &self,
        schema: &Value,
        value: &Value,
        at: &str,
        problems: &mut Vec<Problem>,
        depth: usize,
    ) {
        if problems.len() >= MAX_PROBLEMS {
            return;
        }
        let mut fail = |message: String| {
            problems.push(Problem {
                pointer: at.to_owned(),
                message,
            });
        };
        if depth > MAX_DEPTH {
            return fail("the schema recurses too deeply".into());
        }
        let schema = match schema {
            Value::Bool(true) => return,
            Value::Bool(false) => return fail("no value is allowed here".into()),
            Value::Object(schema) => schema,
            _ => return fail("the schema here is not an object".into()),
        };
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            match resolve(self.root, reference) {
                Ok(target) => self.check(target, value, at, problems, depth + 1),
                Err(error) => problems.push(Problem {
                    pointer: at.to_owned(),
                    message: error,
                }),
            }
        }
        let mut problems_here = Vec::new();
        self.check_value(schema, value, &mut problems_here);
        for message in problems_here {
            problems.push(Problem {
                pointer: at.to_owned(),
                message,
            });
        }
        self.check_children(schema, value, at, problems, depth);
    }

    /// Keywords that judge the value itself.
    fn check_value(&self, schema: &Map<String, Value>, value: &Value, problems: &mut Vec<String>) {
        if let Some(types) = schema.get("type") {
            let allowed: Vec<&str> = match types {
                Value::String(name) => vec![name.as_str()],
                Value::Array(names) => names.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            if !allowed.iter().any(|name| type_matches(name, value)) {
                problems.push(format!(
                    "expected {}, found {}",
                    allowed.join(" or "),
                    type_name(value)
                ));
                return;
            }
        }
        if let Some(choices) = schema.get("enum").and_then(Value::as_array)
            && !choices.iter().any(|choice| same(choice, value))
        {
            let list: Vec<String> = choices.iter().map(Value::to_string).collect();
            problems.push(format!("{value} is not one of {}", list.join(", ")));
        }
        if let Some(expected) = schema.get("const")
            && !same(expected, value)
        {
            problems.push(format!("expected {expected}, found {value}"));
        }
        if let Some(number) = value.as_f64() {
            let limit = |key: &str| schema.get(key).and_then(Value::as_f64);
            if let Some(min) = limit("minimum").filter(|min| number < *min) {
                problems.push(format!("{number} is below the minimum {min}"));
            }
            if let Some(max) = limit("maximum").filter(|max| number > *max) {
                problems.push(format!("{number} is above the maximum {max}"));
            }
            if let Some(min) = limit("exclusiveMinimum").filter(|min| number <= *min) {
                problems.push(format!("{number} must be greater than {min}"));
            }
            if let Some(max) = limit("exclusiveMaximum").filter(|max| number >= *max) {
                problems.push(format!("{number} must be less than {max}"));
            }
            if let Some(step) = limit("multipleOf").filter(|step| *step > 0.)
                && ((number / step).round() * step - number).abs() > 1e-9 * number.abs().max(1.)
            {
                problems.push(format!("{number} is not a multiple of {step}"));
            }
        }
        if let Some(text) = value.as_str() {
            let length = text.chars().count() as u64;
            if let Some(min) = schema
                .get("minLength")
                .and_then(Value::as_u64)
                .filter(|min| length < *min)
            {
                problems.push(format!("text is shorter than {min} characters"));
            }
            if let Some(max) = schema
                .get("maxLength")
                .and_then(Value::as_u64)
                .filter(|max| length > *max)
            {
                problems.push(format!("text is longer than {max} characters"));
            }
        }
        if let Some(items) = value.as_array() {
            let count = items.len() as u64;
            if let Some(min) = schema
                .get("minItems")
                .and_then(Value::as_u64)
                .filter(|min| count < *min)
            {
                problems.push(format!("needs at least {min} items, found {count}"));
            }
            if let Some(max) = schema
                .get("maxItems")
                .and_then(Value::as_u64)
                .filter(|max| count > *max)
            {
                problems.push(format!("allows at most {max} items, found {count}"));
            }
            if schema.get("uniqueItems") == Some(&Value::Bool(true)) {
                let mut seen = HashSet::new();
                if let Some(repeat) = items.iter().find(|item| !seen.insert(item.to_string())) {
                    problems.push(format!("lists {repeat} more than once"));
                }
            }
        }
        if let Some(object) = value.as_object() {
            let count = object.len() as u64;
            if let Some(min) = schema
                .get("minProperties")
                .and_then(Value::as_u64)
                .filter(|min| count < *min)
            {
                problems.push(format!("needs at least {min} fields"));
            }
            if let Some(max) = schema
                .get("maxProperties")
                .and_then(Value::as_u64)
                .filter(|max| count > *max)
            {
                problems.push(format!("allows at most {max} fields"));
            }
            for name in schema
                .get("required")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(name) = name.as_str().filter(|name| !object.contains_key(*name)) {
                    problems.push(format!("missing required field {name:?}"));
                }
            }
        }
    }

    /// Keywords that apply schemas to parts of the value.
    fn check_children(
        &self,
        schema: &Map<String, Value>,
        value: &Value,
        at: &str,
        problems: &mut Vec<Problem>,
        depth: usize,
    ) {
        let depth = depth + 1;
        let mut fail = |message: String| {
            problems.push(Problem {
                pointer: at.to_owned(),
                message,
            })
        };
        let all = |key: &str| {
            schema
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let passing = |key: &str| {
            all(key)
                .filter(|branch| self.passes(branch, value, depth))
                .count()
        };
        // An optional value is one schema or null. A value that is not null
        // gets that schema's own problems instead of a bare "none matches".
        let mut optional_branch = None;
        if schema.contains_key("anyOf") && passing("anyOf") == 0 {
            let mut present = all("anyOf")
                .filter(|branch| branch.get("type").and_then(Value::as_str) != Some("null"));
            optional_branch = match (value.is_null(), present.next(), present.next()) {
                (false, Some(branch), None) if all("anyOf").count() == 2 => Some(branch),
                _ => None,
            };
            if optional_branch.is_none() {
                fail("matches none of the anyOf choices".into());
            }
        }
        let mut tagged_branch = None;
        if schema.contains_key("oneOf") {
            let count = passing("oneOf");
            // A tagged union names its choice in a constant field. When the
            // value names one choice, its own problems say more than a count.
            tagged_branch = (count == 0)
                .then(|| self.tagged_choice(all("oneOf"), value))
                .flatten();
            if count != 1 && tagged_branch.is_none() {
                fail(format!(
                    "must match exactly one oneOf choice, matches {count}"
                ));
            }
        }
        if let Some(not) = schema.get("not")
            && self.passes(not, value, depth)
        {
            fail("matches a schema it must not match".into());
        }
        for branch in all("allOf") {
            self.check(branch, value, at, problems, depth);
        }
        if let Some(branch) = tagged_branch.or(optional_branch) {
            self.check(branch, value, at, problems, depth);
        }
        match value {
            Value::Object(object) => {
                let properties = schema.get("properties").and_then(Value::as_object);
                for (key, child) in object {
                    let pointer = format!("{at}/{}", escape(key));
                    if let Some(names) = schema.get("propertyNames") {
                        self.check(
                            names,
                            &Value::String(key.clone()),
                            &pointer,
                            problems,
                            depth,
                        );
                    }
                    match properties.and_then(|properties| properties.get(key)) {
                        Some(property) => self.check(property, child, &pointer, problems, depth),
                        None => match schema.get("additionalProperties") {
                            Some(Value::Bool(false)) => problems.push(Problem {
                                pointer,
                                message: "this field is not allowed".into(),
                            }),
                            Some(extra) => self.check(extra, child, &pointer, problems, depth),
                            None => {}
                        },
                    }
                }
            }
            Value::Array(items) => {
                let prefix = schema.get("prefixItems").and_then(Value::as_array);
                for (index, item) in items.iter().enumerate() {
                    let pointer = format!("{at}/{index}");
                    match prefix.and_then(|prefix| prefix.get(index)) {
                        Some(schema) => self.check(schema, item, &pointer, problems, depth),
                        None => {
                            if let Some(items) = schema.get("items") {
                                self.check(items, item, &pointer, problems, depth);
                            }
                        }
                    }
                }
                if let Some(contains) = schema.get("contains")
                    && !items.iter().any(|item| self.passes(contains, item, depth))
                {
                    problems.push(Problem {
                        pointer: at.to_owned(),
                        message: "contains no matching item".into(),
                    });
                }
            }
            _ => {}
        }
    }
}

impl<'a> Validator<'a> {
    /// The one choice whose constant fields all equal the value's, such as
    /// `{"type": {"const": "blockout"}}`, when exactly one does.
    fn tagged_choice(
        &self,
        branches: impl Iterator<Item = &'a Value>,
        value: &Value,
    ) -> Option<&'a Value> {
        let object = value.as_object()?;
        let mut named = branches.filter_map(|branch| {
            let branch = match branch.get("$ref").and_then(Value::as_str) {
                Some(reference) => resolve(self.root, reference).ok()?,
                None => branch,
            };
            let constants: Vec<(&String, &Value)> = branch
                .get("properties")?
                .as_object()?
                .iter()
                .filter_map(|(key, property)| Some((key, property.get("const")?)))
                .collect();
            let named = !constants.is_empty()
                && constants.iter().all(|(key, constant)| {
                    object
                        .get(key.as_str())
                        .is_some_and(|field| same(field, constant))
                });
            named.then_some(branch)
        });
        let first = named.next()?;
        named.next().is_none().then_some(first)
    }
}

fn type_matches(name: &str, value: &Value) -> bool {
    match name {
        "integer" => value.as_f64().is_some_and(|number| number.fract() == 0.),
        name => type_name(value) == name || name == "number" && value.is_number(),
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// JSON equality that treats 1 and 1.0 as the same number.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| same(a, b)))
        }
        (a, b) => a == b,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schema() -> Value {
        json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "required": ["weapons"],
            "additionalProperties": false,
            "properties": {
                "weapons": {"type": "array", "items": {"$ref": "#/$defs/weapon"}, "uniqueItems": true}
            },
            "$defs": {
                "weapon": {
                    "type": "object",
                    "required": ["id", "ticks"],
                    "additionalProperties": false,
                    "properties": {
                        "id": {"type": "string", "minLength": 1},
                        "ticks": {"type": "integer", "minimum": 1, "maximum": 60},
                        "slot": {"enum": ["primary", "secondary"]},
                        "sway": {"type": "array", "prefixItems": [{"type": "number"}, {"type": "number"}], "maxItems": 2}
                    }
                }
            }
        })
    }

    #[test]
    fn accepts_a_valid_document_and_reports_each_problem_with_its_pointer() {
        let schema = schema();
        check_schema(&schema).unwrap();
        validate(
            &schema,
            &json!({"weapons": [{"id": "m4a1", "ticks": 4, "slot": "primary", "sway": [0.1, 2]}]}),
        )
        .unwrap();
        let problems = validate(
            &schema,
            &json!({"weapons": [{"id": "", "ticks": 4.5, "slot": "sidearm", "extra": 1}], "other": 1}),
        )
        .unwrap_err();
        let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
        assert!(
            lines.contains(&"/weapons/0/id: text is shorter than 1 characters".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"/weapons/0/ticks: expected integer, found number".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with("/weapons/0/slot: \"sidearm\" is not one of")),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"/weapons/0/extra: this field is not allowed".to_owned()),
            "{lines:?}"
        );
        assert!(
            lines.contains(&"/other: this field is not allowed".to_owned()),
            "{lines:?}"
        );
    }

    #[test]
    fn rejects_unsupported_keywords_and_unresolved_references() {
        let error =
            check_schema(&json!({"properties": {"id": {"type": "string", "pattern": "^a"}}}))
                .unwrap_err();
        assert!(
            error.contains("unsupported JSON Schema keyword \"pattern\""),
            "{error}"
        );
        let error = check_schema(&json!({"items": {"$ref": "#/$defs/missing"}})).unwrap_err();
        assert!(error.contains("does not resolve"), "{error}");
    }

    #[test]
    fn combines_branches() {
        let schema =
            json!({"oneOf": [{"type": "string"}, {"type": "integer"}], "not": {"const": 3}});
        check_schema(&schema).unwrap();
        validate(&schema, &json!("a")).unwrap();
        assert!(validate(&schema, &json!(3)).is_err());
        assert!(validate(&schema, &json!(true)).is_err());
    }

    #[test]
    fn a_named_choice_or_a_present_optional_reports_its_own_fields() {
        let schema = json!({
            "$defs": {"size": {"type": "object", "properties": {"edge": {"type": "integer", "maximum": 9}}}},
            "type": "object",
            "properties": {
                "shape": {"oneOf": [
                    {"type": "object", "properties": {"kind": {"const": "box"}, "size": {"type": "number"}}, "required": ["kind", "size"]},
                    {"type": "object", "properties": {"kind": {"const": "ball"}, "radius": {"type": "number"}}, "required": ["kind", "radius"]}
                ]},
                "size": {"anyOf": [{"$ref": "#/$defs/size"}, {"type": "null"}]}
            }
        });
        check_schema(&schema).unwrap();
        let problems = validate(
            &schema,
            &json!({"shape": {"kind": "ball", "radius": "big"}, "size": {"edge": 12}}),
        )
        .unwrap_err();
        let pointers: Vec<&str> = problems.iter().map(|p| p.pointer.as_str()).collect();
        assert_eq!(pointers, ["/shape/radius", "/size/edge"], "{problems:?}");
        let unnamed = validate(&schema, &json!({"shape": {"kind": "cone"}})).unwrap_err();
        assert_eq!(unnamed[0].pointer, "/shape");
        assert!(unnamed[0].message.contains("oneOf"));
        validate(&schema, &json!({"size": null})).unwrap();
    }
}

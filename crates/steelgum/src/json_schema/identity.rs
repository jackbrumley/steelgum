//! Identity keywords: which values in a document are records and which are
//! references to records.
//!
//! A schema marks a record object with `"x-steelgum-record": "KIND"` and a
//! string that names a record with `"x-steelgum-ref": "KIND"`. A `propertyNames`
//! schema with `x-steelgum-ref` makes the map's keys references. KIND is a
//! record kind such as `"material"` or `"object"`: an [`IdKind`] name.
//! `docs/data-formats.md` describes the plan these keywords serve.
//!
//! The keyword checks run inside [`super::check_schema`], so a kind or game
//! schema with an unknown KIND, or a record without a required `id` and
//! `uuid`, never registers. [`sites`] lists where a document holds records
//! and references, for the project index and the identity migration.

use serde_json::{Map, Value};

use super::{MAX_DEPTH, Validator, escape, resolve};
use crate::identity::index::{UuidStorage, kind_identity};
use crate::references::IdKind;
use steelgum_platform::error_chain::ErrorChain;

/// Marks an object schema whose values are records of a kind.
pub const RECORD: &str = "x-steelgum-record";
/// Marks a string schema whose values name a record of a kind.
pub const REFERENCE: &str = "x-steelgum-ref";

/// The identity keywords [`super::check_schema`] accepts.
pub(super) const KEYWORDS: &[&str] = &[RECORD, REFERENCE];

/// The fields every record schema must require.
const RECORD_FIELDS: &[&str] = &["id", "uuid"];

/// What a document value is to identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteRole {
    /// The value is a record object.
    Record,
    /// The value is a string that names a record.
    Reference,
    /// The value's key in its object names a record.
    ReferenceKey,
}

/// A record or a reference in a document, at a JSON Pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdentitySite {
    pub pointer: String,
    pub role: SiteRole,
    pub kind: IdKind,
}

/// Check the identity keywords of one schema object at schema path `at`.
pub(super) fn check_keywords(
    root: &Value,
    schema: &Map<String, Value>,
    at: &str,
) -> Result<(), String> {
    let record = schema.get(RECORD);
    let reference = schema.get(REFERENCE);
    if record.is_some() && reference.is_some() {
        return Err(format!(
            "{at}: a schema cannot hold both {RECORD} and {REFERENCE}; a record is an object and a reference is a string"
        ));
    }
    if let Some(value) = record {
        record_kind(value, &format!("{at}/{RECORD}"))?;
        check_record(root, schema, at)?;
    }
    if let Some(value) = reference {
        reference_kind(value, &format!("{at}/{REFERENCE}"))?;
        if !holds_strings(root, schema, 0) {
            return Err(format!(
                "{at}: {REFERENCE} marks a value that is not a string. References are stored as strings"
            ));
        }
    }
    Ok(())
}

/// The record kind a keyword names, or why it names none.
fn parse_kind(value: &Value, at: &str) -> Result<IdKind, String> {
    // The kind names are `IdKind`'s serde names, so serde's error lists the
    // accepted names and this module keeps no second copy of them.
    serde_json::from_value(value.clone()).map_err(|error| {
        format!(
            "{at}: {value} is not a record kind Steelgum knows: {}",
            ErrorChain(&error)
        )
    })
}

/// The kind a record mark names. Only kinds whose records keep their UUID
/// in an entry beside their `id` can be marked: a scene keeps its UUID at
/// the top of its own file with its path as its label, a project file keeps
/// it in a `.uid` sidecar, and a key has no UUID (`docs/data-formats.md`).
fn record_kind(value: &Value, at: &str) -> Result<IdKind, String> {
    let kind = parse_kind(value, at)?;
    let identity = kind_identity(kind);
    let kept = match identity.storage {
        UuidStorage::Entry => return Ok(kind),
        UuidStorage::Key => {
            return Err(format!(
                "{at}: a {} is a key, not a record, so it has no UUID and cannot be marked as a record",
                identity.noun
            ));
        }
        UuidStorage::File => "at the top of its own file",
        UuidStorage::Sidecar => "in a `.uid` sidecar file beside it",
    };
    Err(format!(
        "{at}: a {} keeps its UUID {kept}, not in an entry beside an `id`, so no schema marks it as a record. Mark the strings that name it with {REFERENCE}",
        identity.noun
    ))
}

/// The kind a reference mark names. A reference stores a UUID, so it must
/// name a kind with one: an entry, a scene file's own UUID or a project
/// file's sidecar UUID. A key is not a record and has no UUID.
fn reference_kind(value: &Value, at: &str) -> Result<IdKind, String> {
    let kind = parse_kind(value, at)?;
    let identity = kind_identity(kind);
    if !identity.has_uuid() {
        return Err(format!(
            "{at}: a {} is a key, not a record, so it has no UUID for a reference to store",
            identity.noun
        ));
    }
    Ok(kind)
}

/// A record is an object that requires its `id` label and its `uuid`.
fn check_record(root: &Value, schema: &Map<String, Value>, at: &str) -> Result<(), String> {
    if schema.get("type").and_then(Value::as_str) != Some("object") {
        return Err(format!(
            "{at}: {RECORD} marks a schema whose type is not \"object\""
        ));
    }
    let properties = schema.get("properties").and_then(Value::as_object);
    let required: Vec<&str> = schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    for field in RECORD_FIELDS {
        let property = properties
            .and_then(|properties| properties.get(*field))
            .and_then(Value::as_object);
        let holds_text = property.is_some_and(|property| holds_strings(root, property, 0));
        if !holds_text || !required.contains(field) {
            return Err(format!(
                "{at}: a record needs a required string field {field:?}. Every record keeps its `id` label and its `uuid` identity"
            ));
        }
    }
    Ok(())
}

/// Whether a schema's `type`, directly or through its `$ref`, allows strings.
fn holds_strings(root: &Value, schema: &Map<String, Value>, depth: usize) -> bool {
    match schema.get("type") {
        Some(Value::String(name)) => name == "string",
        Some(Value::Array(names)) => names.iter().any(|name| name == "string"),
        Some(_) => false,
        None if depth < MAX_DEPTH => schema
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|reference| resolve(root, reference).ok())
            .and_then(Value::as_object)
            .is_some_and(|target| holds_strings(root, target, depth + 1)),
        None => false,
    }
}

/// Every record and reference in a document, each once, in the order the
/// document's keys and items are visited.
///
/// The schema must have passed [`super::check_schema`]. A value that does
/// not match its schema is skipped, so call this on a validated document.
pub fn sites(schema: &Value, value: &Value) -> Vec<IdentitySite> {
    let mut finder = Finder {
        root: schema,
        sites: Vec::new(),
    };
    finder.visit(schema, value, "", 0);
    finder.sites
}

/// Whether a schema marks records of `kind` anywhere, so a document of it
/// defines those records itself.
pub fn defines_records(schema: &Value, kind: IdKind) -> bool {
    match schema {
        Value::Object(object) => {
            let marked = object
                .get(RECORD)
                .and_then(|name| parse_kind(name, "").ok());
            marked == Some(kind) || object.values().any(|value| defines_records(value, kind))
        }
        Value::Array(items) => items.iter().any(|item| defines_records(item, kind)),
        _ => false,
    }
}

/// [`sites`] for a document an edit has not finished: a reference may
/// still hold a label and a new record may still lack its `uuid`. The walk
/// uses the schema with those two constraints lifted, so a choice such as
/// an optional section still matches and its records and references are
/// found. Everything else must match as in [`sites`].
pub fn unsettled_sites(schema: &Value, value: &Value) -> Vec<IdentitySite> {
    sites(&relaxed(schema), value)
}

/// The schema without the identity constraints an edit fills in: a
/// reference's UUID shape and a record's required `uuid`.
fn relaxed(schema: &Value) -> Value {
    match schema {
        Value::Object(object) => {
            let mut lifted: Map<String, Value> = object
                .iter()
                .map(|(key, value)| (key.clone(), relaxed(value)))
                .collect();
            if object.contains_key(REFERENCE) {
                for constraint in ["minLength", "maxLength", "format"] {
                    lifted.remove(constraint);
                }
            }
            if object.contains_key(RECORD)
                && let Some(Value::Array(required)) = lifted.get_mut("required")
            {
                required.retain(|field| field != "uuid");
            }
            Value::Object(lifted)
        }
        Value::Array(items) => Value::Array(items.iter().map(relaxed).collect()),
        other => other.clone(),
    }
}

struct Finder<'a> {
    root: &'a Value,
    sites: Vec<IdentitySite>,
}

impl Finder<'_> {
    fn visit(&mut self, schema: &Value, value: &Value, at: &str, depth: usize) {
        let Some(schema) = schema.as_object().filter(|_| depth <= MAX_DEPTH) else {
            return;
        };
        if let Some(target) = schema
            .get("$ref")
            .and_then(Value::as_str)
            .and_then(|reference| resolve(self.root, reference).ok())
        {
            self.visit(target, value, at, depth + 1);
        }
        self.mark(schema, value, at);
        let validator = Validator { root: self.root };
        let branches = ["allOf", "anyOf", "oneOf"]
            .into_iter()
            .flat_map(move |key| {
                schema
                    .get(key)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(move |branch| (key, branch))
            });
        for (key, branch) in branches {
            // A choice only describes the value when the value matches it.
            if key == "allOf" || validator.passes(branch, value, depth + 1) {
                self.visit(branch, value, at, depth + 1);
            }
        }
        match value {
            Value::Object(object) => self.visit_object(schema, object, at, depth + 1),
            Value::Array(items) => self.visit_array(schema, items, at, depth + 1),
            _ => {}
        }
    }

    /// Record the value itself when its schema marks it.
    fn mark(&mut self, schema: &Map<String, Value>, value: &Value, at: &str) {
        let marked = [(RECORD, SiteRole::Record), (REFERENCE, SiteRole::Reference)];
        for (keyword, role) in marked {
            let fits = match role {
                SiteRole::Record => value.is_object(),
                _ => value.is_string(),
            };
            if let Some(kind) = schema
                .get(keyword)
                .and_then(|kind| parse_kind(kind, "").ok())
                && fits
            {
                self.push(IdentitySite {
                    pointer: at.to_owned(),
                    role,
                    kind,
                });
            }
        }
    }

    fn visit_object(
        &mut self,
        schema: &Map<String, Value>,
        object: &Map<String, Value>,
        at: &str,
        depth: usize,
    ) {
        let properties = schema.get("properties").and_then(Value::as_object);
        for (key, child) in object {
            let pointer = format!("{at}/{}", escape(key));
            if let Some(names) = schema.get("propertyNames") {
                self.visit_key(names, key, &pointer, depth);
            }
            match properties.and_then(|properties| properties.get(key)) {
                Some(property) => self.visit(property, child, &pointer, depth),
                None => {
                    if let Some(extra) = schema.get("additionalProperties") {
                        self.visit(extra, child, &pointer, depth);
                    }
                }
            }
        }
    }

    /// A key is a reference when its `propertyNames` schema marks one.
    fn visit_key(&mut self, names: &Value, key: &str, pointer: &str, depth: usize) {
        let mut keys = Finder {
            root: self.root,
            sites: Vec::new(),
        };
        keys.visit(names, &Value::String(key.to_owned()), pointer, depth);
        for site in keys.sites {
            if site.role == SiteRole::Reference {
                self.push(IdentitySite {
                    role: SiteRole::ReferenceKey,
                    ..site
                });
            }
        }
    }

    fn visit_array(
        &mut self,
        schema: &Map<String, Value>,
        items: &[Value],
        at: &str,
        depth: usize,
    ) {
        let prefix = schema.get("prefixItems").and_then(Value::as_array);
        for (index, item) in items.iter().enumerate() {
            let pointer = format!("{at}/{index}");
            match prefix.and_then(|prefix| prefix.get(index)) {
                Some(schema) => self.visit(schema, item, &pointer, depth),
                None => {
                    if let Some(items) = schema.get("items") {
                        self.visit(items, item, &pointer, depth);
                    }
                }
            }
        }
    }

    /// Add a site once, when several schema paths reach the same value.
    fn push(&mut self, site: IdentitySite) {
        if !self.sites.contains(&site) {
            self.sites.push(site);
        }
    }
}

#[cfg(test)]
mod tests;

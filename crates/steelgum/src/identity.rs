//! Record identity: UUIDs, labels and the lookup that accepts either.
//!
//! Every persisted record that other data can refer to gets an immutable
//! UUID. Its readable `id` stays as a label a person or agent can rename.
//! This module is the only place that parses, mints or derives a UUID and
//! the only owner of the character rules for labels and generated file
//! stems. See `docs/data-formats.md`.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

pub mod files;
pub mod index;
pub mod kind_files;
pub mod project_files;

/// The length of the canonical text form, `8-4-4-4-12` hexadecimal digits.
const CANONICAL_LENGTH: usize = 36;
/// Byte positions of the hyphens in the canonical text form.
const HYPHENS: [usize; 4] = [8, 13, 18, 23];
/// The version tools mint, time-ordered so new records sort last.
const MINTED_VERSION: usize = 7;
/// The version the format migration derives from labels.
const DERIVED_VERSION: usize = 5;

/// A record's identity: an RFC 9562 UUID of version 7 (minted) or version 5
/// (derived by the migration).
///
/// It reads and writes only the canonical text form, 36 lowercase
/// hexadecimal characters with hyphens at 8-4-4-4-12, so text equality is
/// identity equality and a text search finds every use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Uuid(uuid::Uuid);

#[derive(Debug, Error, PartialEq, Eq)]
pub enum IdentityError {
    #[error(
        "{0:?} is not a canonical UUID: use 36 lowercase hexadecimal characters with hyphens at 8-4-4-4-12"
    )]
    NotCanonical(String),
    #[error("{0:?} is the nil UUID, which names no record")]
    Nil(String),
    #[error("{0:?} is the max UUID, which names no record")]
    Max(String),
    #[error(
        "{text:?} is a version {version} UUID. Records use version 7, or version 5 from the migration"
    )]
    UnsupportedVersion { text: String, version: usize },
    #[error("{0:?} is not an RFC 9562 UUID: its variant bits are wrong")]
    UnsupportedVariant(String),
    #[error("the record to look up is empty: give a label or a UUID")]
    EmptyLookup,
}

impl Uuid {
    /// A new UUIDv7 for a record a tool creates.
    pub fn mint() -> Self {
        Self(uuid::Uuid::now_v7())
    }

    /// The UUIDv5 the format migration gives an existing record, from the
    /// project's UUID and the name `steelgum/KIND/SCOPE/LABEL`, or
    /// `steelgum/KIND/LABEL` for a record whose label is unique in the whole
    /// project. The same inputs give the same UUID on every machine and
    /// branch.
    pub fn derive(project: Uuid, kind: &str, scope: Option<&str>, label: &str) -> Self {
        let name = match scope {
            Some(scope) => format!("steelgum/{kind}/{scope}/{label}"),
            None => format!("steelgum/{kind}/{label}"),
        };
        Self(uuid::Uuid::new_v5(&project.0, name.as_bytes()))
    }

    /// Parse the canonical text form of a version 5 or 7 UUID. Every other
    /// form, version, the nil UUID and the max UUID are errors.
    pub fn parse(text: &str) -> Result<Self, IdentityError> {
        if !is_canonical(text) {
            return Err(IdentityError::NotCanonical(text.to_owned()));
        }
        let parsed = uuid::Uuid::parse_str(text)
            .map_err(|_| IdentityError::NotCanonical(text.to_owned()))?;
        if parsed.is_nil() {
            return Err(IdentityError::Nil(text.to_owned()));
        }
        if parsed.is_max() {
            return Err(IdentityError::Max(text.to_owned()));
        }
        let version = parsed.get_version_num();
        if version != MINTED_VERSION && version != DERIVED_VERSION {
            return Err(IdentityError::UnsupportedVersion {
                text: text.to_owned(),
                version,
            });
        }
        if parsed.get_variant() != uuid::Variant::RFC4122 {
            return Err(IdentityError::UnsupportedVariant(text.to_owned()));
        }
        Ok(Self(parsed))
    }

    /// Parse a version 7 UUID written in source, such as a registry ID.
    ///
    /// It runs at compile time in a `const` or `static` item, so a
    /// malformed, nil or non-version-7 UUID fails the build. Only tools
    /// mint these (`cargo dev mint-uuid`), so a derived version 5 UUID is
    /// refused too.
    ///
    /// ```compile_fail
    /// const BROKEN: steelgum::Uuid = steelgum::Uuid::parse_const("not-a-uuid");
    /// ```
    pub const fn parse_const(text: &'static str) -> Self {
        if !is_canonical(text) {
            panic!(
                "a UUID in source must be 36 lowercase hexadecimal characters with hyphens at 8-4-4-4-12"
            );
        }
        let parsed = match uuid::Uuid::try_parse(text) {
            Ok(parsed) => parsed,
            Err(_) => panic!("a UUID in source must parse as an RFC 9562 UUID"),
        };
        if parsed.is_nil() {
            panic!("a UUID in source must not be the nil UUID");
        }
        if parsed.get_version_num() != MINTED_VERSION {
            panic!("a UUID in source must be version 7: mint one with `cargo dev mint-uuid`");
        }
        if !matches!(parsed.get_variant(), uuid::Variant::RFC4122) {
            panic!("a UUID in source must have the RFC 9562 variant bits");
        }
        Self(parsed)
    }
}

impl fmt::Display for Uuid {
    /// The canonical lowercase hyphenated form.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0.hyphenated(), formatter)
    }
}

impl Serialize for Uuid {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Uuid {
    /// Accepts only what [`Uuid::parse`] accepts.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

impl schemars::JsonSchema for Uuid {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Uuid".into()
    }

    /// A 36-character string with `format: "uuid"`. Steelgum's schema
    /// validator has no `pattern`, so [`Uuid::parse`] checks the rest when
    /// the value is loaded.
    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let mut schema = serde_json::Map::new();
        schema.insert("type".into(), "string".into());
        schema.insert("format".into(), "uuid".into());
        schema.insert("minLength".into(), CANONICAL_LENGTH.into());
        schema.insert("maxLength".into(), CANONICAL_LENGTH.into());
        schema.insert(
            "description".into(),
            "A record UUID: canonical lowercase RFC 9562 text, version 7 or 5. Tools mint it; never type one.".into(),
        );
        schemars::Schema::from(schema)
    }
}

/// Whether `label` is a valid record label or key: lowercase ASCII letters,
/// digits, `-` and `_`, and not shaped like a UUID. Tool input reads a
/// UUID-shaped string as a UUID, so a label in that shape could never be
/// looked up.
///
/// It is a `const fn` so a typed ID such as a kind ID can check its label
/// when the build evaluates the constant.
pub const fn valid_label(label: &str) -> bool {
    let bytes = label.as_bytes();
    if bytes.is_empty() || is_uuid_shaped(label) {
        return false;
    }
    let mut at = 0;
    while at < bytes.len() {
        if !name_byte(bytes[at]) && bytes[at] != b'_' {
            return false;
        }
        at += 1;
    }
    true
}

/// Whether `stem` is a valid name for a file a tool writes, such as a
/// screenshot or a saved view: lowercase ASCII letters, digits and `-`.
///
/// A stem is not a record key, so it is never read as a UUID. It is
/// stricter than a label (no `_`) so every generated file name has one
/// spelling style.
pub fn valid_file_stem(stem: &str) -> bool {
    !stem.is_empty() && stem.bytes().all(name_byte)
}

/// The characters labels and file stems share.
const fn name_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
}

/// How a tool argument names a record: by its UUID or by its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    Uuid(Uuid),
    /// A label, or a project-relative path for a file. Its scope comes from
    /// the argument that holds it.
    Label(String),
}

impl Lookup {
    /// Read a tool argument. A string shaped like a UUID, in either letter
    /// case, must be a valid canonical UUID. Anything else is a label.
    pub fn parse(text: &str) -> Result<Self, IdentityError> {
        if text.is_empty() {
            return Err(IdentityError::EmptyLookup);
        }
        if is_uuid_shaped(text) {
            return Uuid::parse(text).map(Self::Uuid);
        }
        Ok(Self::Label(text.to_owned()))
    }
}

impl fmt::Display for Lookup {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Uuid(uuid) => write!(formatter, "{uuid}"),
            Self::Label(label) => write!(formatter, "{label}"),
        }
    }
}

/// Hyphens at 8-4-4-4-12 and hexadecimal digits elsewhere, in either case.
///
/// Written with `while` loops so [`Uuid::parse_const`] can run it at
/// compile time.
const fn is_uuid_shaped(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != CANONICAL_LENGTH {
        return false;
    }
    let mut at = 0;
    while at < bytes.len() {
        let fits = if is_hyphen_position(at) {
            bytes[at] == b'-'
        } else {
            bytes[at].is_ascii_hexdigit()
        };
        if !fits {
            return false;
        }
        at += 1;
    }
    true
}

/// Whether the canonical text form has a hyphen at byte `at`.
const fn is_hyphen_position(at: usize) -> bool {
    let mut index = 0;
    while index < HYPHENS.len() {
        if HYPHENS[index] == at {
            return true;
        }
        index += 1;
    }
    false
}

/// The UUID shape with lowercase hexadecimal digits only.
const fn is_canonical(text: &str) -> bool {
    if !is_uuid_shaped(text) {
        return false;
    }
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_uppercase() {
            return false;
        }
        at += 1;
    }
    true
}

#[cfg(test)]
mod tests;

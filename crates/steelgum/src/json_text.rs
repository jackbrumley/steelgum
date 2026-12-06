//! JSON documents edited as text, so a tool's change touches only the values
//! it changed and the rest of the file keeps its layout for review in Git.
//!
//! [`Node`] keeps object keys in file order and numbers as their written
//! literals, so a round trip never reorders keys or reformats numbers. An edit
//! builds a new tree, and [`rewrite`] replaces only the spans that differ,
//! rendering new values in the style of their neighbours.

mod rewrite;
pub mod stored_f32;
mod value;

use std::fmt;

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;

pub use rewrite::{Numbers, rewrite};
pub use value::parse_value;

/// A JSON value with object keys in document order and numbers as literals.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Null,
    Bool(bool),
    /// The number's literal text, for example `0.5` or `12`.
    Number(String),
    String(String),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
}

impl Node {
    /// Parse JSON text, keeping key order and number literals.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let raw: &RawValue = serde_json::from_str(text)?;
        Self::from_raw(raw.get())
    }

    fn from_raw(text: &str) -> Result<Self, serde_json::Error> {
        let text = text.trim();
        Ok(match text.as_bytes().first() {
            Some(b'{') => {
                let Entries(entries) = serde_json::from_str(text)?;
                Self::Object(
                    entries
                        .into_iter()
                        .map(|(key, raw)| Ok((key, Self::from_raw(raw.get())?)))
                        .collect::<Result<_, serde_json::Error>>()?,
                )
            }
            Some(b'[') => {
                let items: Vec<&RawValue> = serde_json::from_str(text)?;
                Self::Array(
                    items
                        .into_iter()
                        .map(|raw| Self::from_raw(raw.get()))
                        .collect::<Result<_, _>>()?,
                )
            }
            Some(b'"') => Self::String(serde_json::from_str(text)?),
            Some(b't' | b'f') => Self::Bool(serde_json::from_str(text)?),
            Some(b'n') => {
                serde_json::from_str::<()>(text)?;
                Self::Null
            }
            _ => {
                serde_json::from_str::<serde_json::Number>(text)?;
                Self::Number(text.to_owned())
            }
        })
    }

    /// Convert a value. Object keys keep the value's own iteration order.
    pub fn from_value(value: &serde_json::Value) -> Self {
        use serde_json::Value;
        match value {
            Value::Null => Self::Null,
            Value::Bool(value) => Self::Bool(*value),
            Value::Number(number) => Self::Number(number.to_string()),
            Value::String(text) => Self::String(text.clone()),
            Value::Array(items) => Self::Array(items.iter().map(Self::from_value).collect()),
            Value::Object(map) => Self::Object(
                map.iter()
                    .map(|(key, value)| (key.clone(), Self::from_value(value)))
                    .collect(),
            ),
        }
    }

    /// Convert `value` with object keys in the order `order` writes them, for
    /// a document a type describes only in part, such as a playtest route
    /// whose game-owned fields the type does not list. Keys `order` lacks
    /// follow in the value's own order. Every value comes from `value`, so
    /// no field the type leaves out is lost.
    pub fn ordered_like(value: &serde_json::Value, order: &Self) -> Self {
        use serde_json::Value;
        match (value, order) {
            (Value::Object(map), Self::Object(ordered)) => {
                let known = ordered.iter().filter_map(|(key, order)| {
                    map.get(key)
                        .map(|value| (key.clone(), Self::ordered_like(value, order)))
                });
                let rest = map
                    .iter()
                    .filter(|(key, _)| !ordered.iter().any(|(name, _)| name == *key))
                    .map(|(key, value)| (key.clone(), Self::from_value(value)));
                Self::Object(known.chain(rest).collect())
            }
            (Value::Array(items), Self::Array(ordered)) if items.len() == ordered.len() => {
                Self::Array(
                    items
                        .iter()
                        .zip(ordered)
                        .map(|(item, order)| Self::ordered_like(item, order))
                        .collect(),
                )
            }
            _ => Self::from_value(value),
        }
    }

    /// Serialize a typed value, keeping its field order. Whole floats are
    /// written as integers (`5`, not `5.0`), as authored files write them.
    pub fn from_serialize(value: &impl Serialize) -> Result<Self, serde_json::Error> {
        let mut node = Self::parse(&serde_json::to_string(value)?)?;
        node.trim_whole_numbers();
        Ok(node)
    }

    fn trim_whole_numbers(&mut self) {
        match self {
            Self::Number(literal) => {
                if let Some(whole) = literal.strip_suffix(".0") {
                    *literal = whole.to_owned();
                }
            }
            Self::Array(items) => items.iter_mut().for_each(Self::trim_whole_numbers),
            Self::Object(entries) => entries
                .iter_mut()
                .for_each(|(_, value)| value.trim_whole_numbers()),
            _ => {}
        }
    }

    /// Compact JSON text.
    pub fn to_json(&self) -> String {
        let mut text = String::new();
        rewrite::render_compact(self, false, &mut text);
        text
    }

    /// Indented JSON text: nested containers on their own lines, short flat
    /// values on one line.
    pub fn to_pretty(&self) -> String {
        let mut text = String::new();
        rewrite::render_pretty(self, "", &mut text);
        text
    }

    /// The value as `serde_json::Value`, for typed parsing and schema checks.
    pub fn to_value(&self) -> Result<serde_json::Value, serde_json::Error> {
        serde_json::from_str(&self.to_json())
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "boolean",
            Self::Number(_) => "number",
            Self::String(_) => "string",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
        }
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(entries) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    /// The value at an RFC 6901 JSON Pointer such as `/weapons/0/name`.
    /// Array tokens may also be `key=value`, as in [`array_index`].
    pub fn pointer(&self, pointer: &str) -> Option<&Self> {
        let tokens = pointer_tokens(pointer).ok()?;
        tokens.iter().try_fold(self, |node, token| match node {
            Self::Object(_) => node.get(token),
            Self::Array(items) => array_index(items, token).ok().map(|at| &items[at]),
            _ => None,
        })
    }
}

impl Serialize for Node {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let raw = RawValue::from_string(self.to_json()).map_err(serde::ser::Error::custom)?;
        raw.serialize(serializer)
    }
}

/// Split an RFC 6901 pointer into unescaped reference tokens.
pub fn pointer_tokens(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = pointer.strip_prefix('/') else {
        return Err(format!("JSON Pointer {pointer:?} must start with '/'"));
    };
    rest.split('/')
        .map(|token| {
            if token
                .match_indices('~')
                .any(|(at, _)| !matches!(token.as_bytes().get(at + 1), Some(b'0' | b'1')))
            {
                return Err(format!(
                    "JSON Pointer {pointer:?} has an invalid '~' escape"
                ));
            }
            Ok(token.replace("~1", "/").replace("~0", "~"))
        })
        .collect()
}

/// The index an array pointer token names: a number, or `key=value`, which
/// selects the one item whose `key` field is that string or number.
pub fn array_index(items: &[Node], token: &str) -> Result<usize, String> {
    if let Some((key, wanted)) = token.split_once('=') {
        let matches: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| match item.get(key) {
                Some(Node::String(text)) => text == wanted,
                Some(Node::Number(literal)) => literal == wanted,
                _ => false,
            })
            .map(|(at, _)| at)
            .collect();
        return match matches[..] {
            [at] => Ok(at),
            [] => Err(format!("no item has {key} = {wanted:?}")),
            _ => Err(format!("several items have {key} = {wanted:?}")),
        };
    }
    if token.is_empty()
        || !token.bytes().all(|byte| byte.is_ascii_digit())
        || token.len() > 1 && token.starts_with('0')
    {
        return Err(format!("{token:?} is not an array index"));
    }
    token
        .parse::<usize>()
        .ok()
        .filter(|at| *at < items.len())
        .ok_or_else(|| format!("index {token} is past the end of the array"))
}

/// Object entries in document order, borrowing each value's text.
struct Entries<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Entries<'a> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct EntryVisitor;
        impl<'de> Visitor<'de> for EntryVisitor {
            type Value = Entries<'de>;
            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, &'de RawValue)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, &'de RawValue>()? {
                    if entries.iter().any(|(existing, _)| *existing == key) {
                        return Err(de::Error::custom(format!("duplicate key {key:?}")));
                    }
                    entries.push((key, value));
                }
                Ok(Entries(entries))
            }
        }
        deserializer.deserialize_map(EntryVisitor)
    }
}

#[cfg(test)]
mod tests;

//! File text read into a [`Value`] under the rule [`super::Node::parse`]
//! keeps: no object names a member twice.
//!
//! `serde_json` keeps the last of two members with one name, while a typed
//! read such as [`crate::Scene::from_json`] refuses the file. Every loader
//! that turns a Steelgum file's text into a value for a kind's checks reads
//! it here, so validation and play accept the same files.

use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

/// Parse JSON text, refusing an object that names a member twice. The
/// error gives the line and column, as every `serde_json` error does.
pub fn parse_value(text: &[u8]) -> Result<Value, serde_json::Error> {
    serde_json::from_slice::<Unique>(text).map(|Unique(value)| value)
}

/// A value whose objects name each member once.
struct Unique(Value);

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueVisitor).map(Unique)
    }
}

struct UniqueVisitor;

impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Value;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_bool<E>(self, value: bool) -> Result<Value, E> {
        Ok(Value::Bool(value))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Value, E> {
        Ok(Value::from(value))
    }

    fn visit_str<E>(self, value: &str) -> Result<Value, E> {
        Ok(Value::String(value.to_owned()))
    }

    fn visit_string<E>(self, value: String) -> Result<Value, E> {
        Ok(Value::String(value))
    }

    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(Unique(value)) = items.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut members: A) -> Result<Value, A::Error> {
        let mut object = Map::new();
        while let Some((name, Unique(value))) = members.next_entry::<String, Unique>()? {
            if object.contains_key(&name) {
                return Err(de::Error::custom(format!("duplicate key {name:?}")));
            }
            object.insert(name, value);
        }
        Ok(Value::Object(object))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::parse_value;

    #[test]
    fn reads_what_serde_json_reads() {
        let text = br#"{"a": [1, -2, 2.5, 18446744073709551615, "x", null, true], "b": {}}"#;
        let expected: serde_json::Value = serde_json::from_slice(text).unwrap();
        assert_eq!(parse_value(text).unwrap(), expected);
        assert_eq!(parse_value(b"3").unwrap(), json!(3));
    }

    #[test]
    fn refuses_a_member_named_twice_at_any_depth() {
        for text in [
            r#"{"kind": "a", "kind": "a"}"#,
            r#"{"objects": [{"id": "door", "id": "door"}]}"#,
        ] {
            let error = parse_value(text.as_bytes()).unwrap_err().to_string();
            assert!(error.contains("duplicate key"), "{error}");
            assert!(error.contains("line 1"), "{error}");
        }
    }

    /// Found by the kind loader property tests: a scene with a member named
    /// twice passed the scene kind's checks, which validation runs, while
    /// the scene loader refused it.
    #[test]
    fn validation_and_the_scene_loader_refuse_the_same_duplicate() {
        let scene = r#"{"kind": "steelgum.scene", "version": 7,
          "uuid": "01900000-0000-7000-8000-000000000001", "groups": [],
          "objects": [{"id": "floor", "id": "floor", "uuid": "01900000-0000-7000-8000-000000000002",
            "center": [0, 0, 0], "size": [1, 1, 1], "color": [1, 2, 3], "solid": true}]}"#;
        assert!(crate::Scene::from_json(scene).is_err());
        let error = parse_value(scene.as_bytes()).unwrap_err().to_string();
        assert!(error.contains("duplicate key \"id\""), "{error}");
        let single = scene.replacen(r#""id": "floor", "#, "", 1);
        assert!(crate::Scene::from_json(&single).is_ok());
        assert!(parse_value(single.as_bytes()).is_ok());
    }

    #[test]
    fn keeps_the_nesting_limit() {
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        assert!(parse_value(deep.as_bytes()).is_err());
    }
}

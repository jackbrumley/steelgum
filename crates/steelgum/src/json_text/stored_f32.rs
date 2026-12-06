//! Serialize the `f32` values a scene stores at the precision it stores them.
//!
//! `serde_json` widens an `f32` to the nearest `f64` when it builds a
//! `serde_json::Value`, so a stored `0.05` reached tool replies as
//! `0.05000000074505806`. These functions serialize the `f64` nearest the
//! `f32`'s shortest decimal instead, so both JSON text and values read
//! `0.05`. Scene files keep their bytes: the shortest decimal is the text
//! `serde_json` already wrote for the `f32`.
//!
//! Use them with `#[serde(serialize_with = ...)]` on every `f32` field of an
//! authored scene type.

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};

/// The `f64` nearest `value`'s shortest round-trip decimal. JSON has no
/// infinity or NaN, and `serde_json` would write either as `null`, so a
/// value that is not finite is refused: an input beyond `f32`'s range,
/// such as `1e39`, reads as infinity.
fn decimal<E: serde::ser::Error>(value: f32) -> Result<f64, E> {
    if !value.is_finite() {
        return Err(E::custom(format!(
            "a scene stores only finite numbers, not {value}; numbers must lie within ±{:e}",
            f32::MAX
        )));
    }
    // `f32`'s `Display` is its shortest round-trip decimal, which `f64` parses.
    value.to_string().parse().map_err(|error| {
        E::custom(format!(
            "could not widen {value}: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })
}

/// One stored `f32`, for the containers below.
struct Stored(f32);

impl Serialize for Stored {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(decimal(self.0)?)
    }
}

pub fn value<S: Serializer>(value: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    Stored(*value).serialize(serializer)
}

pub fn optional<S: Serializer>(value: &Option<f32>, serializer: S) -> Result<S::Ok, S::Error> {
    value.map(Stored).serialize(serializer)
}

pub fn array<S: Serializer, const N: usize>(
    values: &[f32; N],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    values.map(Stored).serialize(serializer)
}

/// A list of stored `f32` tuples, such as a mesh's vertex positions.
#[expect(
    clippy::ptr_arg,
    reason = "serde's serialize_with passes the field's own type, a Vec"
)]
pub fn arrays<S: Serializer, const N: usize>(
    values: &Vec<[f32; N]>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(values.iter().map(|values| StoredTuple(values)))
}

/// Several lists of stored `f32` tuples, such as a mesh's UV sets.
#[expect(
    clippy::ptr_arg,
    reason = "serde's serialize_with passes the field's own type, a Vec"
)]
pub fn array_lists<S: Serializer, const N: usize>(
    lists: &Vec<Vec<[f32; N]>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(lists.iter().map(|list| StoredTuples(list)))
}

/// An optional list of stored `f32` tuples, such as a mesh's tangents.
pub fn optional_arrays<S: Serializer, const N: usize>(
    values: &Option<Vec<[f32; N]>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    values.as_deref().map(StoredTuples).serialize(serializer)
}

/// A list of tuples of stored `f32`s.
struct StoredTuples<'a, const N: usize>(&'a [[f32; N]]);

impl<const N: usize> Serialize for StoredTuples<'_, N> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|values| StoredTuple(values)))
    }
}

/// One tuple of stored `f32`s, such as a vertex position.
struct StoredTuple<'a>(&'a [f32]);

impl Serialize for StoredTuple<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|value| Stored(*value)))
    }
}

pub fn optional_array<S: Serializer>(
    values: &Option<[f32; 3]>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    values
        .map(|values| values.map(Stored))
        .serialize(serializer)
}

pub fn map<S: Serializer, K: Serialize>(
    values: &BTreeMap<K, f32>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_map(values.iter().map(|(key, value)| (key, Stored(*value))))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::SceneObject;

    const SCENE: &str = r#"{"version": 5, "objects": [
  {"id": "plate", "center": [0.05, 0.1, -47.025], "size": [1, 0.3, 1e-7], "color": [9, 9, 9], "solid": false,
   "rotation": [0, 33.3, 0], "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2.2}},
  {"id": "door", "center": [1, 1, 1], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true}
]}
"#;

    #[test]
    fn refuses_a_value_json_cannot_hold() {
        let mut plate = crate::scene_fixture::load(SCENE)
            .unwrap()
            .object("plate")
            .unwrap()
            .clone();
        plate.center[1] = f32::INFINITY;
        let error = serde_json::to_value(&plate).unwrap_err().to_string();
        assert!(error.contains("only finite numbers, not inf"), "{error}");
    }

    #[test]
    fn values_keep_the_stored_decimal() {
        let scene = crate::scene_fixture::load(SCENE).unwrap();
        let plate: &SceneObject = scene.object("plate").unwrap();
        let value = serde_json::to_value(plate).unwrap();
        assert_eq!(value["center"], json!([0.05, 0.1, -47.025]));
        assert_eq!(value["size"], json!([1.0, 0.3, 1e-7]));
        assert_eq!(value["rotation"], json!([0.0, 33.3, 0.0]));
        assert_eq!(value["behavior"]["lift"], json!(2.2));
        let text = serde_json::to_string(&value).unwrap();
        assert!(!text.contains("0000000"), "{text}");
    }

    #[test]
    fn text_matches_what_the_f32_wrote() {
        for value in [0.05_f32, 0.1, -47.025, 1e-7, 3.4e38, 16_777_216.0, 0.0] {
            let widened = serde_json::to_string(&super::Stored(value)).unwrap();
            assert_eq!(widened, serde_json::to_string(&value).unwrap());
            assert_eq!(widened.parse::<f32>().unwrap(), value);
        }
    }
}

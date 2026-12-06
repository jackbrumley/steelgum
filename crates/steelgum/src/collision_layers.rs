//! Collision layers: which kinds of query an object stops.
//!
//! Every scene object lists the layers it blocks in `blocks`:
//!
//! ```json
//! {"id": "ceiling", "blocks": ["camera", "projectiles"], ...}
//! ```
//!
//! A ceiling the subject may jump through can still stop the camera and
//! shots, and a mannequin can stop cameras and fired rays but not
//! characters. `movement` is what characters move against and `bodies`
//! what simulated bodies, such as loose structure pieces, collide with, so
//! a railing can stop the player while debris tumbles through it.
//! An empty list blocks nothing, as a trigger volume or a marker. The set
//! of layers is closed and genre-neutral; [`CollisionLayer`] is its one
//! owner. A file may list layers in any order, but never one twice, and
//! Steelgum writes them in [`CollisionLayer::ALL`] order, so diffs stay
//! stable.
//!
//! Every collision query names the one layer it asks about, and in play
//! [`crate::logic::Logic::blocks`] gives the layers an object blocks now:
//! its authored ones, or those the game set at runtime with
//! [`crate::logic::Logic::set_blocks`], such as a door it has opened.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One kind of collision query.
#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, Ord, PartialEq, PartialOrd, Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum CollisionLayer {
    /// Characters move against it.
    Movement,
    /// Simulated bodies, such as loose structure pieces, collide with it.
    Bodies,
    /// Camera probes stop at it.
    Camera,
    /// Fired things and hit rays stop at it.
    Projectiles,
}

impl CollisionLayer {
    /// Every layer, in the order files list them.
    pub const ALL: [Self; 4] = [
        Self::Movement,
        Self::Bodies,
        Self::Camera,
        Self::Projectiles,
    ];

    /// The layer's stable ID, as files store it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Movement => "movement",
            Self::Bodies => "bodies",
            Self::Camera => "camera",
            Self::Projectiles => "projectiles",
        }
    }

    /// The layer's name, as the editor shows it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Movement => "Movement",
            Self::Bodies => "Bodies",
            Self::Camera => "Camera",
            Self::Projectiles => "Projectiles",
        }
    }

    /// What blocking the layer means, as the editor explains it.
    pub fn description(self) -> &'static str {
        match self {
            Self::Movement => "Characters move against it.",
            Self::Bodies => "Simulated bodies, such as loose structure pieces, collide with it.",
            Self::Camera => "Camera probes stop at it.",
            Self::Projectiles => "Fired things and hit rays stop at it.",
        }
    }

    fn bit(self) -> u8 {
        match self {
            Self::Movement => 1,
            Self::Bodies => 2,
            Self::Camera => 4,
            Self::Projectiles => 8,
        }
    }
}

/// The set of layers an object blocks.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct CollisionLayers(u8);

impl CollisionLayers {
    /// Blocks nothing.
    pub const NONE: Self = Self(0);
    /// Blocks every layer, as a wall does.
    pub const ALL: Self = Self(0b1111);

    /// The set holding exactly `layers`.
    pub fn of(layers: &[CollisionLayer]) -> Self {
        layers
            .iter()
            .fold(Self::NONE, |set, layer| set.with(*layer))
    }

    pub fn contains(self, layer: CollisionLayer) -> bool {
        self.0 & layer.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    /// The set with `layer` added.
    #[must_use]
    pub fn with(self, layer: CollisionLayer) -> Self {
        Self(self.0 | layer.bit())
    }

    /// The set with `layer` removed.
    #[must_use]
    pub fn without(self, layer: CollisionLayer) -> Self {
        Self(self.0 & !layer.bit())
    }

    /// The layers in the set, in [`CollisionLayer::ALL`] order.
    pub fn iter(self) -> impl Iterator<Item = CollisionLayer> {
        CollisionLayer::ALL
            .into_iter()
            .filter(move |layer| self.contains(*layer))
    }

    /// The set as bits, for a query engine that filters by bit mask.
    pub fn bits(self) -> u8 {
        self.0
    }

    /// The set the bits from [`Self::bits`] stand for, or `None` for bits
    /// that name no layer.
    pub fn from_bits(bits: u8) -> Option<Self> {
        (bits & !Self::ALL.0 == 0).then_some(Self(bits))
    }
}

/// The layers' names for people, such as "Movement, Camera", or "Nothing".
impl std::fmt::Display for CollisionLayers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.is_empty() {
            return formatter.write_str("Nothing");
        }
        let names: Vec<&str> = self.iter().map(CollisionLayer::label).collect();
        formatter.write_str(&names.join(", "))
    }
}

impl Serialize for CollisionLayers {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.iter())
    }
}

impl<'de> Deserialize<'de> for CollisionLayers {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let listed = Vec::<CollisionLayer>::deserialize(deserializer)?;
        let mut layers = Self::NONE;
        for layer in listed {
            if layers.contains(layer) {
                return Err(D::Error::custom(format!(
                    "the layer {:?} is listed more than once",
                    layer.id()
                )));
            }
            layers = layers.with(layer);
        }
        Ok(layers)
    }
}

impl JsonSchema for CollisionLayers {
    fn schema_name() -> Cow<'static, str> {
        "CollisionLayers".into()
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "The collision layers the object blocks, each at most once. Empty blocks nothing.",
            "type": "array",
            "items": generator.subschema_for::<CollisionLayer>(),
            "uniqueItems": true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<CollisionLayers, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    #[test]
    fn layers_are_written_in_enum_order_whatever_order_they_were_read_in() {
        let layers = parse(r#"["projectiles", "movement"]"#).unwrap();
        assert_eq!(
            serde_json::to_string(&layers).unwrap(),
            r#"["movement","projectiles"]"#
        );
        assert_eq!(
            serde_json::to_string(&CollisionLayers::ALL).unwrap(),
            r#"["movement","bodies","camera","projectiles"]"#
        );
    }

    #[test]
    fn an_empty_or_partial_list_is_valid() {
        assert_eq!(parse("[]").unwrap(), CollisionLayers::NONE);
        let camera = parse(r#"["camera"]"#).unwrap();
        assert!(camera.contains(CollisionLayer::Camera));
        assert!(!camera.contains(CollisionLayer::Movement));
        assert!(!camera.contains(CollisionLayer::Bodies));
        assert!(!camera.contains(CollisionLayer::Projectiles));
    }

    #[test]
    fn unknown_duplicate_and_empty_layers_are_refused() {
        let unknown = parse(r#"["walls"]"#).unwrap_err();
        assert!(unknown.contains("unknown variant `walls`"), "{unknown}");
        let empty = parse(r#"[""]"#).unwrap_err();
        assert!(empty.contains("unknown variant ``"), "{empty}");
        let twice = parse(r#"["camera", "camera"]"#).unwrap_err();
        assert!(
            twice.contains("\"camera\" is listed more than once"),
            "{twice}"
        );
        assert!(parse("true").is_err(), "the old solid flag is not a list");
    }

    #[test]
    fn the_schema_refuses_unknown_and_repeated_layers() {
        let schema = crate::json_schema::inline_schema::<CollisionLayers>();
        let check = |value| crate::json_schema::validate(&schema, &value).is_ok();
        assert!(check(serde_json::json!([])));
        assert!(check(serde_json::json!(["camera", "movement"])));
        assert!(!check(serde_json::json!(["camera", "camera"])));
        assert!(!check(serde_json::json!([""])));
        assert!(!check(serde_json::json!(["walls"])));
    }

    #[test]
    fn sets_name_their_layers_for_people() {
        assert_eq!(CollisionLayers::NONE.to_string(), "Nothing");
        assert_eq!(
            CollisionLayers::of(&[CollisionLayer::Projectiles, CollisionLayer::Movement])
                .to_string(),
            "Movement, Projectiles"
        );
    }

    #[test]
    fn sets_add_remove_and_round_trip_through_bits() {
        let set = CollisionLayers::NONE
            .with(CollisionLayer::Camera)
            .with(CollisionLayer::Projectiles)
            .without(CollisionLayer::Camera);
        assert_eq!(set, CollisionLayers::of(&[CollisionLayer::Projectiles]));
        assert_eq!(CollisionLayers::from_bits(set.bits()), Some(set));
        assert_eq!(CollisionLayers::from_bits(16), None);
        assert_eq!(
            CollisionLayers::from_bits(2),
            Some(CollisionLayers::of(&[CollisionLayer::Bodies]))
        );
        assert_eq!(
            CollisionLayers::ALL.iter().collect::<Vec<_>>(),
            CollisionLayer::ALL
        );
    }

    mod in_a_scene {
        use crate::Scene;

        const UUID: &str = "01900000-0000-7000-8000-000000000001";
        const WALL: &str = "01900000-0000-7000-8000-000000000002";

        fn scene(objects: &str) -> String {
            format!(
                r#"{{"kind":"steelgum.scene","version":7,"uuid":"{UUID}","objects":[{objects}]}}"#
            )
        }

        #[test]
        fn rejects_unknown_repeated_empty_and_missing_layers() {
            let with_blocks = |blocks: &str| {
                scene(&format!(
                    r#"{{"id":"wall","uuid":"{WALL}","center":[0,0,1],"size":[2,3,4],"color":[1,1,1],"blocks":{blocks}}}"#
                ))
            };
            for (blocks, expected) in [
                (r#"["walls"]"#, "unknown variant `walls`"),
                (r#"[""]"#, "unknown variant ``"),
                (r#"["camera","camera"]"#, "listed more than once"),
            ] {
                let error = Scene::from_json(&with_blocks(blocks)).expect_err(blocks);
                let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
                assert!(message.contains(expected), "{blocks}: {message}");
            }
            let missing = scene(&format!(
                r#"{{"id":"wall","uuid":"{WALL}","center":[0,0,1],"size":[2,3,4],"color":[1,1,1]}}"#
            ));
            let message = steelgum_platform::error_chain::ErrorChain(
                &Scene::from_json(&missing).unwrap_err(),
            )
            .to_string();
            assert!(message.contains("missing field `blocks`"), "{message}");
            let solid = scene(&format!(
                r#"{{"id":"wall","uuid":"{WALL}","center":[0,0,1],"size":[2,3,4],"color":[1,1,1],"blocks":[],"solid":true}}"#
            ));
            assert!(
                Scene::from_json(&solid).is_err(),
                "solid is gone in version 7"
            );
        }

        #[test]
        fn an_empty_or_partial_layer_list_loads_and_writes_in_enum_order() {
            let ceiling = format!(
                r#"{{"id":"wall","uuid":"{WALL}","center":[0,0,1],"size":[2,3,4],"color":[1,1,1],"blocks":["projectiles","camera"]}}"#
            );
            let marker = r#"{"id":"marker","uuid":"01900000-0000-7000-8000-000000000003","center":[0,0,5],"size":[1,1,1],"color":[1,1,1],"blocks":[]}"#;
            let loaded = Scene::from_json(&scene(&format!("{ceiling},{marker}"))).unwrap();
            assert!(loaded.object("marker").unwrap().blocks.is_empty());
            let written = loaded.to_json().unwrap();
            let value: serde_json::Value = serde_json::from_str(&written).unwrap();
            assert_eq!(
                value["objects"][0]["blocks"],
                serde_json::json!(["camera", "projectiles"])
            );
        }
    }
}

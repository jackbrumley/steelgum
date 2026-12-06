//! Steelgum's authored scene data and validation.

pub mod animation;
pub mod assets;
pub mod audio;
pub mod build;
pub mod camera;
pub mod capture;
pub mod character;
pub mod check_exit;
pub mod collision_layers;
pub mod compatibility;
pub mod day_cycle;
pub mod declaration;
pub mod dependencies;
pub mod documents;
pub mod environment;
pub mod file_edit;
pub mod frame_times;
#[cfg(test)]
#[path = "tests/fuzz.rs"]
mod fuzz;
pub mod game_settings;
pub mod gameplay_bindings;
pub mod identity;
pub mod input;
pub mod interaction;
pub mod job;
pub mod json_patch;
pub mod json_schema;
pub mod json_text;
pub mod kinds;
pub mod logic;
pub mod look;
pub mod materials;
pub mod object_properties;
pub mod pause_menu;
pub mod playtest;
pub mod project;
pub mod recipe;
pub mod references;
pub mod registry;
pub mod reload;
pub mod rendering;
pub mod review;
pub mod scene_create;
mod scene_directory;
pub mod scene_edit;
#[cfg(any(test, feature = "test-support"))]
#[path = "tests/scene_fixture.rs"]
pub mod scene_fixture;
mod scene_groups;
mod scene_identity;
#[cfg(test)]
mod scene_identity_tests;
mod scene_kind;
pub mod scene_lights;
pub mod scene_links;
mod scene_migration;
pub mod scene_ops;
mod scene_rotation;
pub mod scene_structures;
mod scene_warnings;
pub mod subject;
pub mod telemetry;
pub mod verify_game;

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use collision_layers::{CollisionLayer, CollisionLayers};
pub use identity::Uuid;

/// The only scene version this engine reads, the registered kind
/// `steelgum.scene`. Version 7 added the file header, the scene's `uuid`,
/// object and group `uuid`s, stores every reference as a UUID and replaced
/// each object's `solid` flag with the collision layers it `blocks`. Older
/// scenes are refused with an error naming `steelgum --upgrade-project`.
pub const SCENE_VERSION: u32 = 7;
/// The registered kind ID of scene files.
pub const SCENE_KIND: kinds::KindId = kinds::KindId::new("steelgum.scene");
pub const MAX_DISPLAY_NAME_LENGTH: usize = 128;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-steelgum-record" = "object"))]
pub struct SceneObject {
    /// The object's label, unique among the scene's objects and groups.
    /// Renameable; `uuid` is its identity.
    pub id: String,
    /// The object's identity. Tools mint it; it never changes.
    pub uuid: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub center: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub size: [f32; 3],
    pub color: [u8; 3],
    /// The collision layers the object blocks, such as `["camera"]` for a
    /// ceiling that stops the camera but not movement. Empty blocks nothing.
    pub blocks: CollisionLayers,
    /// Rotation in degrees about X, Y and Z: yaw about Y, then pitch about X,
    /// then roll about Z, so a yaw adds to any rotation already authored.
    /// `size` is measured along the rotated axes. None is unrotated.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::json_text::stored_f32::optional_array"
    )]
    pub rotation: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub behavior: Option<Behavior>,
    /// Typed gameplay values, declared in the project's `object_properties`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, object_properties::PropertyValue>,
    /// The UUID of a surface material in the project's `materials.json`,
    /// drawn instead of the flat colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "material"))]
    pub material: Option<Uuid>,
    /// How the object moves when a trigger activates it. See [`logic`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mover: Option<logic::Mover>,
    /// The subject can use the object with an input action. See [`interaction`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interactable: Option<interaction::Interactable>,
    /// A point or spot light cast from the object's centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub light: Option<scene_lights::Light>,
}

/// A renderer-independent behavior definition attached to an authored object.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Behavior {
    /// Lifts a target that blocks movement straight up by `lift` metres at
    /// once, the first time the subject enters this object, which must not
    /// block movement, and keeps it there.
    OpenDoorOnEnter {
        /// The UUID of the door object in this scene.
        #[schemars(extend("x-steelgum-ref" = "object"))]
        target: Uuid,
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        lift: f32,
    },
    /// Moves the subject to another scene, or elsewhere in this one.
    EnterScene {
        /// The UUID of the destination scene file.
        #[schemars(extend("x-steelgum-ref" = "scene"))]
        scene: Uuid,
        /// The UUID of the object in the destination scene to arrive at.
        #[schemars(extend("x-steelgum-ref" = "object"))]
        arrival: Uuid,
    },
    /// Activates the target object's mover. See [`logic`].
    Activate {
        /// The UUID of the object in this scene whose mover activates.
        #[schemars(extend("x-steelgum-ref" = "object"))]
        target: Uuid,
        on: logic::Activation,
    },
}

impl Behavior {
    /// The object a trigger acts on. Every reader of trigger links, such as
    /// references, renames and copies, goes through this and [`Self::target_mut`].
    pub fn target(&self) -> Option<Uuid> {
        match self {
            Self::OpenDoorOnEnter { target, .. } | Self::Activate { target, .. } => Some(*target),
            Self::EnterScene { .. } => None,
        }
    }

    pub fn target_mut(&mut self) -> Option<&mut Uuid> {
        match self {
            Self::OpenDoorOnEnter { target, .. } | Self::Activate { target, .. } => Some(target),
            Self::EnterScene { .. } => None,
        }
    }
}

/// A named set of objects that the editor lists, selects, moves and duplicates
/// as one item. Members keep their own world positions.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-steelgum-record" = "object"))]
pub struct SceneGroup {
    /// The group's label, unique among the scene's objects and groups.
    pub id: String,
    /// The group's identity. Tools mint it; it never changes.
    pub uuid: Uuid,
    pub name: String,
    /// The UUIDs of the objects and groups in the group.
    #[schemars(extend("items" = {"type": "string", "format": "uuid", "minLength": 36, "maxLength": 36, "x-steelgum-ref": "object"}))]
    pub members: Vec<Uuid>,
    /// Typed gameplay values for the group as a whole, such as a building's role.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub properties: std::collections::BTreeMap<String, object_properties::PropertyValue>,
    /// Makes the group's objects glued, destructible pieces.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<scene_structures::Structure>,
}

impl SceneObject {
    /// The authored display name, falling back to the stable ID.
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.id)
    }

    /// Tests a square footprint against the object's world bounds in the XZ plane.
    pub fn overlaps_footprint(&self, position: [f32; 2], half_width: f32) -> bool {
        let extent = self.world_extent();
        (position[0] - self.center[0]).abs() < extent[0] / 2.0 + half_width
            && (position[1] - self.center[2]).abs() < extent[2] / 2.0 + half_width
    }
}

#[derive(Debug)]
pub struct Scene {
    document: SceneDocument,
    coplanar_overlaps: OnceLock<Vec<[usize; 2]>>,
}

#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
struct SceneDocument {
    kind: String,
    version: u32,
    /// The scene file's identity, which stays when the file moves.
    uuid: Uuid,
    /// Sun, ambient light, sky and fog. None uses the project's lighting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    environment: Option<environment::Environment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<SceneGroup>,
    objects: Vec<SceneObject>,
}

#[derive(Debug, Error)]
pub enum SceneError {
    #[error("could not parse scene JSON")]
    Json(#[from] serde_json::Error),
    /// The file is not a current `steelgum.scene` document: an older
    /// version, which names the upgrade command, a newer one, or no header.
    #[error(transparent)]
    Header(#[from] kinds::KindError),
    #[error(transparent)]
    EngineKinds(#[from] kinds::EngineKindsError),
    #[error(
        "object ID {0:?} must contain only lowercase ASCII letters, digits, hyphens, or underscores, and must not be shaped like a UUID"
    )]
    InvalidId(String),
    #[error("duplicate scene object ID {0:?}")]
    DuplicateId(String),
    #[error("UUID {uuid} names both {first:?} and {second:?}; every record needs its own UUID")]
    DuplicateUuid {
        uuid: Uuid,
        first: String,
        second: String,
    },
    #[error(
        "{holder:?} names {uuid} as its {role}, but no object or group in the scene has that UUID"
    )]
    Dangling {
        holder: String,
        role: &'static str,
        uuid: Uuid,
    },
    #[error("{holder:?} names the group {group:?} as its {role}, which must be an object")]
    NotAnObject {
        holder: String,
        role: &'static str,
        group: String,
    },
    #[error(
        "the edit changes the UUID of {0}. A UUID never changes: change the record's fields, or make a new record under another label"
    )]
    UuidChanged(String),
    #[error(
        "object {0:?} needs a non-empty display name of up to {MAX_DISPLAY_NAME_LENGTH} characters without control characters"
    )]
    InvalidName(String),
    #[error("object {0:?} must have a finite center and finite, positive size")]
    InvalidBounds(String),
    #[error("object {0:?} needs a rotation of finite degrees")]
    InvalidRotation(String),
    #[error(
        "trigger {0:?} must not block movement, and needs a different target that blocks movement, has no mover and a finite positive lift"
    )]
    InvalidDoorTrigger(String),
    #[error("scene exit {0:?} must not block movement")]
    InvalidSceneExit(String),
    #[error(
        "{0:?} has invalid properties: keys must be stable IDs and values finite numbers, true or false, or short text"
    )]
    InvalidProperties(String),
    #[error("invalid scene environment: {0}")]
    InvalidEnvironment(String),
    #[error("object {object:?} has an invalid light: {reason}")]
    InvalidLight { object: String, reason: String },
    #[error(
        "group {0:?} needs a unique ID, a valid name and at least one existing object that no other group lists"
    )]
    InvalidGroup(String),
    #[error("structure group {group:?} is invalid: {reason}")]
    InvalidStructure { group: String, reason: String },
    /// Rules broken inside objects, each at a JSON Pointer into the scene file.
    #[error("{}", describe_problems(.0))]
    Problems(Vec<json_schema::Problem>),
}

impl SceneError {
    /// The object or group the error is about, when it names one.
    pub fn subject(&self) -> Option<&str> {
        match self {
            Self::InvalidId(id)
            | Self::DuplicateId(id)
            | Self::DuplicateUuid { second: id, .. }
            | Self::Dangling { holder: id, .. }
            | Self::NotAnObject { holder: id, .. }
            | Self::InvalidName(id)
            | Self::InvalidBounds(id)
            | Self::InvalidRotation(id)
            | Self::InvalidDoorTrigger(id)
            | Self::InvalidSceneExit(id)
            | Self::InvalidProperties(id)
            | Self::InvalidGroup(id)
            | Self::InvalidStructure { group: id, .. }
            | Self::InvalidLight { object: id, .. } => Some(id),
            Self::Json(_)
            | Self::Header(_)
            | Self::EngineKinds(_)
            | Self::UuidChanged(_)
            | Self::InvalidEnvironment(_)
            | Self::Problems(_) => None,
        }
    }
}

fn describe_problems(problems: &[json_schema::Problem]) -> String {
    let lines: Vec<String> = problems.iter().map(ToString::to_string).collect();
    lines.join("; ")
}

impl Scene {
    fn new(document: SceneDocument) -> Self {
        Self {
            document,
            coplanar_overlaps: OnceLock::new(),
        }
    }

    /// A new empty scene with a minted UUID.
    fn empty() -> Self {
        Self::new(SceneDocument {
            kind: SCENE_KIND.as_str().to_owned(),
            version: SCENE_VERSION,
            uuid: Uuid::mint(),
            environment: None,
            groups: Vec::new(),
            objects: Vec::new(),
        })
    }

    pub fn from_json(source: &str) -> Result<Self, SceneError> {
        let scene = Self::draft(source)?;
        scene.check_content()?;
        Ok(scene)
    }

    /// Every scene rule on a parsed document.
    fn checked(document: SceneDocument) -> Result<Self, SceneError> {
        let scene = Self::draft_document(document)?;
        scene.check_content()?;
        Ok(scene)
    }

    /// Parse a scene whose header, labels, UUIDs and group membership are
    /// sound but whose content may still break the scene rules, as between
    /// the operations of an edit batch. Edits address objects and groups
    /// through these checks. Anything loaded, played or written goes
    /// through [`Scene::from_json`] instead.
    pub(crate) fn draft(source: &str) -> Result<Self, SceneError> {
        scene_identity::require_current(source)?;
        Self::draft_document(serde_json::from_str(source)?)
    }

    /// [`Scene::draft`] on a parsed document.
    fn draft_document(scene: SceneDocument) -> Result<Self, SceneError> {
        let mut ids = HashSet::new();
        for object in &scene.objects {
            if !identity::valid_label(&object.id) {
                return Err(SceneError::InvalidId(object.id.clone()));
            }
            if !ids.insert(&object.id) {
                return Err(SceneError::DuplicateId(object.id.clone()));
            }
        }
        scene_identity::check_unique(&scene)?;
        scene_groups::validate(&scene.groups, &scene.objects)?;
        Ok(Self::new(scene))
    }

    /// Every scene rule beyond the ones [`Scene::draft`] checks.
    fn check_content(&self) -> Result<(), SceneError> {
        let scene = &self.document;
        if let Some(environment) = &scene.environment {
            environment
                .validate()
                .map_err(SceneError::InvalidEnvironment)?;
        }
        for object in &scene.objects {
            if object.name.as_deref().is_some_and(|name| !valid_name(name)) {
                return Err(SceneError::InvalidName(object.id.clone()));
            }
            if !object.center.iter().all(|value| value.is_finite())
                || !object
                    .size
                    .iter()
                    .all(|value| value.is_finite() && *value > 0.0)
            {
                return Err(SceneError::InvalidBounds(object.id.clone()));
            }
            if let Some(rotation) = object.rotation
                && !rotation.iter().all(|degrees| degrees.is_finite())
            {
                return Err(SceneError::InvalidRotation(object.id.clone()));
            }
            if !object_properties::well_formed(&object.properties) {
                return Err(SceneError::InvalidProperties(object.id.clone()));
            }
            if let Some(light) = &object.light {
                light
                    .validate()
                    .map_err(|reason| SceneError::InvalidLight {
                        object: object.id.clone(),
                        reason,
                    })?;
            }
        }
        for group in &scene.groups {
            if !object_properties::well_formed(&group.properties) {
                return Err(SceneError::InvalidProperties(group.id.clone()));
            }
        }
        scene_identity::check_targets(self)?;
        for object in self.objects() {
            match &object.behavior {
                Some(Behavior::OpenDoorOnEnter { target, lift })
                    if object.blocks.contains(CollisionLayer::Movement)
                        || *target == object.uuid
                        || self.object_by_uuid(*target).is_none_or(|door| {
                            !door.blocks.contains(CollisionLayer::Movement) || door.mover.is_some()
                        })
                        || !lift.is_finite()
                        || *lift <= 0. =>
                {
                    return Err(SceneError::InvalidDoorTrigger(object.id.clone()));
                }
                Some(Behavior::EnterScene { .. })
                    if object.blocks.contains(CollisionLayer::Movement) =>
                {
                    return Err(SceneError::InvalidSceneExit(object.id.clone()));
                }
                _ => {}
            }
        }
        scene_structures::validate(self)?;
        let mut problems = logic::problems(self);
        problems.extend(interaction::problems(self));
        if !problems.is_empty() {
            return Err(SceneError::Problems(problems));
        }
        Ok(())
    }

    /// The scene file's identity.
    pub fn uuid(&self) -> Uuid {
        self.document.uuid
    }

    pub fn objects(&self) -> &[SceneObject] {
        &self.document.objects
    }

    fn objects_mut(&mut self) -> &mut Vec<SceneObject> {
        self.coplanar_overlaps.take();
        &mut self.document.objects
    }

    /// The object with this label.
    pub fn object(&self, id: &str) -> Option<&SceneObject> {
        self.objects().iter().find(|object| object.id == id)
    }

    /// The scene's authored environment. Use [`environment::resolve`] for
    /// the lighting to draw it with.
    pub fn environment(&self) -> Option<&environment::Environment> {
        self.document.environment.as_ref()
    }

    pub fn groups(&self) -> &[SceneGroup] {
        &self.document.groups
    }

    /// The group with this label.
    pub fn group(&self, id: &str) -> Option<&SceneGroup> {
        self.groups().iter().find(|group| group.id == id)
    }

    /// The group that directly lists an object or group, by label, if any.
    pub fn group_of(&self, item: &str) -> Option<&SceneGroup> {
        let uuid = self.uuid_of(item)?;
        self.groups()
            .iter()
            .find(|group| group.members.contains(&uuid))
    }

    pub fn to_json(&self) -> Result<String, SceneError> {
        Ok(serde_json::to_string_pretty(&self.document)?)
    }
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_DISPLAY_NAME_LENGTH
        && !name.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "01900000-0000-7000-8000-000000000001";
    const WALL: &str = "01900000-0000-7000-8000-000000000002";

    fn object() -> String {
        format!(
            r#"{{"id":"wall","uuid":"{WALL}","center":[0,0,1],"size":[2,3,4],"color":[123,111,22],"blocks":["movement","camera","projectiles"]}}"#
        )
    }

    fn scene(objects: &str) -> String {
        format!(r#"{{"kind":"steelgum.scene","version":7,"uuid":"{UUID}","objects":[{objects}]}}"#)
    }

    #[test]
    fn round_trip_preserves_authored_identity() {
        let scene = Scene::from_json(&scene(&object())).expect("valid scene");
        let reloaded =
            Scene::from_json(&scene.to_json().expect("serializable scene")).expect("reload scene");
        let wall = reloaded.object("wall").expect("stable ID");
        assert_eq!(wall.center, [0.0, 0.0, 1.0]);
        assert_eq!(wall.uuid.to_string(), WALL);
        assert_eq!(reloaded.uuid().to_string(), UUID);
    }

    #[test]
    fn rejects_duplicate_identity() {
        let error = Scene::from_json(&scene(&format!("{},{}", object(), object())))
            .expect_err("duplicate IDs are ambiguous");
        assert!(matches!(error, SceneError::DuplicateId(id) if id == "wall"));
    }
}

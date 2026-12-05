//! Steelgum's authored scene data and validation.

pub mod animation;
pub mod assets;
pub mod audio;
pub mod build;
pub mod camera;
pub mod capture;
pub mod character;
pub mod check_exit;
pub mod compatibility;
pub mod day_cycle;
pub mod declaration;
pub mod dependencies;
pub mod documents;
pub mod environment;
pub mod error_chain;
pub mod file_edit;
pub mod frame_times;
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
pub mod log;
pub mod logic;
pub mod look;
pub mod materials;
pub mod object_properties;
pub mod pause_menu;
pub mod playtest;
pub mod project;
pub mod recipe;
pub mod references;
pub mod reload;
pub mod rendering;
pub mod review;
pub mod scene_create;
pub mod scene_edit;
mod scene_groups;
pub mod scene_lights;
pub mod scene_links;
pub mod scene_ops;
mod scene_rotation;
pub mod scene_structures;
#[cfg(test)]
mod scene_version_tests;
mod scene_warnings;
pub mod subject;
pub mod telemetry;
// Test helpers other crates share through the `test-support` feature, which
// only their dev-dependencies enable, so no shipped build compiles them.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod verify_game;

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Version 2 added object groups, version 3 typed object properties and
/// version 4 destructible structures, object rotation and group properties,
/// version 5 surface materials, and version 6 movers, interactables,
/// `activate` triggers, the scene environment and object lights. Older
/// scenes load unchanged and gain the version an edit first needs.
const SCENE_VERSION: u32 = 6;
const FIRST_GROUP_VERSION: u32 = 2;
pub(crate) const FIRST_PROPERTIES_VERSION: u32 = 3;
/// Structures, rotation and group properties arrived together in one version.
pub(crate) const FIRST_STRUCTURE_ROTATION_VERSION: u32 = 4;
pub(crate) const FIRST_MATERIAL_VERSION: u32 = 5;
/// Scene logic, the environment and object lights arrived together in one version.
pub(crate) const FIRST_LOGIC_VERSION: u32 = 6;
pub const MAX_DISPLAY_NAME_LENGTH: usize = 128;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SceneObject {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub center: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub size: [f32; 3],
    pub color: [u8; 3],
    pub solid: bool,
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
    /// A surface material from the project's `materials.json`, drawn instead of the flat colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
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
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Behavior {
    /// Lifts a solid target straight up by `lift` metres at once, the first
    /// time the subject enters this pass-through object, and keeps it there.
    OpenDoorOnEnter {
        target: String,
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        lift: f32,
    },
    EnterScene {
        scene: std::path::PathBuf,
        arrival: String,
    },
    /// Activates the target object's mover. See [`logic`].
    Activate {
        target: String,
        on: logic::Activation,
    },
}

impl Behavior {
    /// The object a trigger acts on. Every reader of trigger links, such as
    /// references, renames and copies, goes through this and [`Self::target_mut`].
    pub fn target(&self) -> Option<&str> {
        match self {
            Self::OpenDoorOnEnter { target, .. } | Self::Activate { target, .. } => Some(target),
            Self::EnterScene { .. } => None,
        }
    }

    pub fn target_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::OpenDoorOnEnter { target, .. } | Self::Activate { target, .. } => Some(target),
            Self::EnterScene { .. } => None,
        }
    }
}

/// A named set of objects that the editor lists, selects, moves and duplicates
/// as one item. Members keep their own world positions.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SceneGroup {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SceneDocument {
    version: u32,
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
    #[error("unsupported scene version {0}, expected 1 to {SCENE_VERSION}")]
    UnsupportedVersion(u32),
    #[error(
        "object ID {0:?} must contain only lowercase ASCII letters, digits, hyphens, or underscores, and must not be shaped like a UUID"
    )]
    InvalidId(String),
    #[error("duplicate scene object ID {0:?}")]
    DuplicateId(String),
    #[error(
        "object {0:?} needs a non-empty display name of up to {MAX_DISPLAY_NAME_LENGTH} characters without control characters"
    )]
    InvalidName(String),
    #[error("object {0:?} must have a finite center and finite, positive size")]
    InvalidBounds(String),
    #[error("object {0:?} needs a rotation of finite degrees")]
    InvalidRotation(String),
    #[error(
        "object rotation and group properties need scene version {FIRST_STRUCTURE_ROTATION_VERSION} or later"
    )]
    RotationNeedsVersion,
    #[error(
        "trigger {0:?} needs a different, solid target without a mover and a finite positive lift"
    )]
    InvalidDoorTrigger(String),
    #[error(
        "scene exit {0:?} must be pass-through and name a project-relative scene and a valid arrival ID"
    )]
    InvalidSceneExit(String),
    #[error("groups need scene version {FIRST_GROUP_VERSION} or later")]
    GroupsNeedVersion,
    #[error("object properties need scene version {FIRST_PROPERTIES_VERSION} or later")]
    PropertiesNeedVersion,
    #[error(
        "{0:?} has invalid properties: keys must be stable IDs and values finite numbers, true or false, or short text"
    )]
    InvalidProperties(String),
    #[error("surface materials need scene version {FIRST_MATERIAL_VERSION} or later")]
    MaterialNeedsVersion,
    #[error("object {0:?} names a material that is not a valid stable ID")]
    InvalidMaterialId(String),
    #[error("invalid scene environment: {0}")]
    InvalidEnvironment(String),
    #[error("object {object:?} has an invalid light: {reason}")]
    InvalidLight { object: String, reason: String },
    #[error(
        "group {0:?} needs a unique ID, a valid name and at least one existing object that no other group lists"
    )]
    InvalidGroup(String),
    #[error(
        "destructible structures need scene version {FIRST_STRUCTURE_ROTATION_VERSION} or later"
    )]
    StructuresNeedVersion,
    #[error("structure group {group:?} is invalid: {reason}")]
    InvalidStructure { group: String, reason: String },
    #[error(
        "movers, interactables, activate triggers, the scene environment and object lights need scene version {FIRST_LOGIC_VERSION} or later"
    )]
    LogicNeedsVersion,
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
            | Self::InvalidName(id)
            | Self::InvalidBounds(id)
            | Self::InvalidRotation(id)
            | Self::InvalidDoorTrigger(id)
            | Self::InvalidSceneExit(id)
            | Self::InvalidProperties(id)
            | Self::InvalidMaterialId(id)
            | Self::InvalidGroup(id)
            | Self::InvalidStructure { group: id, .. }
            | Self::InvalidLight { object: id, .. } => Some(id),
            Self::Json(_)
            | Self::UnsupportedVersion(_)
            | Self::RotationNeedsVersion
            | Self::GroupsNeedVersion
            | Self::PropertiesNeedVersion
            | Self::MaterialNeedsVersion
            | Self::StructuresNeedVersion
            | Self::LogicNeedsVersion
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

    fn empty() -> Self {
        Self::new(SceneDocument {
            version: SCENE_VERSION,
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

    /// Parse a scene whose shape, IDs and group membership are sound but
    /// whose content may still break the scene rules, as between the
    /// operations of an edit batch. Edits address objects and groups through
    /// these checks. Anything loaded, played or written goes through
    /// [`Scene::from_json`] instead.
    pub(crate) fn draft(source: &str) -> Result<Self, SceneError> {
        let scene: SceneDocument = serde_json::from_str(source)?;
        if !(1..=SCENE_VERSION).contains(&scene.version) {
            return Err(SceneError::UnsupportedVersion(scene.version));
        }
        let mut ids = HashSet::new();
        for object in &scene.objects {
            if !identity::valid_label(&object.id) {
                return Err(SceneError::InvalidId(object.id.clone()));
            }
            if !ids.insert(&object.id) {
                return Err(SceneError::DuplicateId(object.id.clone()));
            }
        }
        scene_groups::validate(&scene.groups, &ids)?;
        Ok(Self::new(scene))
    }

    /// Every scene rule beyond the ones [`Scene::draft`] checks.
    fn check_content(&self) -> Result<(), SceneError> {
        let scene = &self.document;
        if !scene.groups.is_empty() && scene.version < FIRST_GROUP_VERSION {
            return Err(SceneError::GroupsNeedVersion);
        }
        if scene.version < FIRST_STRUCTURE_ROTATION_VERSION
            && scene.groups.iter().any(|group| group.structure.is_some())
        {
            return Err(SceneError::StructuresNeedVersion);
        }
        if let Some(environment) = &scene.environment {
            if scene.version < FIRST_LOGIC_VERSION {
                return Err(SceneError::LogicNeedsVersion);
            }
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
            if let Some(rotation) = object.rotation {
                if scene.version < FIRST_STRUCTURE_ROTATION_VERSION {
                    return Err(SceneError::RotationNeedsVersion);
                }
                if !rotation.iter().all(|degrees| degrees.is_finite()) {
                    return Err(SceneError::InvalidRotation(object.id.clone()));
                }
            }
            if !object.properties.is_empty() {
                if scene.version < FIRST_PROPERTIES_VERSION {
                    return Err(SceneError::PropertiesNeedVersion);
                }
                if !object_properties::well_formed(&object.properties) {
                    return Err(SceneError::InvalidProperties(object.id.clone()));
                }
            }
            let logic = object.mover.is_some()
                || object.interactable.is_some()
                || matches!(object.behavior, Some(Behavior::Activate { .. }));
            if logic && scene.version < FIRST_LOGIC_VERSION {
                return Err(SceneError::LogicNeedsVersion);
            }
            if let Some(material) = &object.material {
                if scene.version < FIRST_MATERIAL_VERSION {
                    return Err(SceneError::MaterialNeedsVersion);
                }
                if !identity::valid_label(material) {
                    return Err(SceneError::InvalidMaterialId(object.id.clone()));
                }
            }
            if let Some(light) = &object.light {
                if scene.version < FIRST_LOGIC_VERSION {
                    return Err(SceneError::LogicNeedsVersion);
                }
                light
                    .validate()
                    .map_err(|reason| SceneError::InvalidLight {
                        object: object.id.clone(),
                        reason,
                    })?;
            }
        }
        for group in &scene.groups {
            if !group.properties.is_empty() {
                if scene.version < FIRST_STRUCTURE_ROTATION_VERSION {
                    return Err(SceneError::RotationNeedsVersion);
                }
                if !object_properties::well_formed(&group.properties) {
                    return Err(SceneError::InvalidProperties(group.id.clone()));
                }
            }
        }
        for object in self.objects() {
            match &object.behavior {
                Some(Behavior::OpenDoorOnEnter { target, lift })
                    if object.solid
                        || target == &object.id
                        || self
                            .object(target)
                            .is_none_or(|door| !door.solid || door.mover.is_some())
                        || !lift.is_finite()
                        || *lift <= 0. =>
                {
                    return Err(SceneError::InvalidDoorTrigger(object.id.clone()));
                }
                Some(Behavior::EnterScene { scene, arrival })
                    if object.solid
                        || project::validate_relative(scene).is_err()
                        || !identity::valid_label(arrival) =>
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

    pub fn objects(&self) -> &[SceneObject] {
        &self.document.objects
    }

    fn objects_mut(&mut self) -> &mut Vec<SceneObject> {
        self.coplanar_overlaps.take();
        &mut self.document.objects
    }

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

    pub fn group(&self, id: &str) -> Option<&SceneGroup> {
        self.groups().iter().find(|group| group.id == id)
    }

    /// The group that directly lists an object or group, if any.
    pub fn group_of(&self, object: &str) -> Option<&SceneGroup> {
        self.groups()
            .iter()
            .find(|group| group.members.iter().any(|member| member == object))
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

    const OBJECT: &str =
        r#"{"id":"wall","center":[0,0,1],"size":[2,3,4],"color":[123,111,22],"solid":true}"#;

    #[test]
    fn round_trip_preserves_authored_identity() {
        let scene = Scene::from_json(&format!(r#"{{"version":1,"objects":[{OBJECT}]}}"#))
            .expect("valid scene");
        let reloaded =
            Scene::from_json(&scene.to_json().expect("serializable scene")).expect("reload scene");
        assert_eq!(
            reloaded.object("wall").expect("stable ID").center,
            [0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn rejects_duplicate_identity() {
        let error = Scene::from_json(&format!(r#"{{"version":1,"objects":[{OBJECT},{OBJECT}]}}"#))
            .expect_err("duplicate IDs are ambiguous");
        assert!(matches!(error, SceneError::DuplicateId(id) if id == "wall"));
    }
}

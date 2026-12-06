//! Read-only references from gameplay roles to authored scene objects.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::identity::Uuid;
use crate::project::ProjectError;
use crate::scene_directory::SceneDirectory;
use crate::scene_links::{LinkError, LinkedScenes, read_scene};
use crate::{CollisionLayer, Scene, SceneObject};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameplayBinding {
    /// The UUID of the scene that holds the object.
    #[schemars(extend("x-steelgum-ref" = "scene"))]
    pub scene: Uuid,
    pub role: String,
    /// The UUID of the bound object in that scene.
    #[schemars(extend("x-steelgum-ref" = "object"))]
    pub object: Uuid,
    /// What the object must block or let through. Absent takes any object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "ObjectRequirement")]
    pub requirement: Option<ObjectRequirement>,
}

pub(crate) fn validate_declarations(
    manifest: &Path,
    bindings: &[GameplayBinding],
) -> Result<(), ProjectError> {
    let invalid = |reason| ProjectError::Invalid {
        path: manifest.to_owned(),
        reason,
    };
    let mut roles = HashSet::new();
    for binding in bindings {
        if !crate::identity::valid_label(&binding.role) {
            return Err(invalid("gameplay binding roles must be stable IDs"));
        }
        if !roles.insert((binding.scene, &binding.role)) {
            return Err(invalid(
                "gameplay binding roles must be unique within each scene",
            ));
        }
    }
    Ok(())
}

/// A collision layer the bound object must block, or must let through, as
/// `{"blocks": "movement"}` or `{"passes": "movement"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ObjectRequirement {
    /// The object must block this collision layer.
    Blocks(CollisionLayer),
    /// The object must not block this collision layer.
    Passes(CollisionLayer),
}

impl ObjectRequirement {
    pub fn label(self) -> String {
        match self {
            Self::Blocks(layer) => format!("Object that blocks {}", layer.label()),
            Self::Passes(layer) => format!("Object that lets {} through", layer.label()),
        }
    }
}

#[derive(Debug, Error)]
pub enum BindingObjectError {
    #[error("object is missing")]
    Missing,
    #[error("object must block the {:?} collision layer", .0.id())]
    MustBlock(CollisionLayer),
    #[error("object must not block the {:?} collision layer", .0.id())]
    MustPass(CollisionLayer),
}

impl GameplayBinding {
    pub fn object_in<'a>(&self, scene: &'a Scene) -> Result<&'a SceneObject, BindingObjectError> {
        let object = scene
            .object_by_uuid(self.object)
            .ok_or(BindingObjectError::Missing)?;
        match self.requirement {
            Some(ObjectRequirement::Blocks(layer)) if !object.blocks.contains(layer) => {
                Err(BindingObjectError::MustBlock(layer))
            }
            Some(ObjectRequirement::Passes(layer)) if object.blocks.contains(layer) => {
                Err(BindingObjectError::MustPass(layer))
            }
            _ => Ok(object),
        }
    }

    /// The requirement as the editor lists it.
    pub fn requirement_label(&self) -> String {
        self.requirement
            .map_or_else(|| "Any object".to_owned(), ObjectRequirement::label)
    }
}

#[derive(Debug, Error)]
pub enum GameplayBindingError {
    #[error("gameplay binding {role:?} could not load its scene {scene}")]
    Scene {
        role: String,
        /// The scene's path, or its UUID when no scene file has it.
        scene: String,
        #[source]
        cause: Box<LinkError>,
    },
    #[error("gameplay binding {role:?} in {scene} references the object {object}")]
    Object {
        role: String,
        scene: PathBuf,
        object: Uuid,
        #[source]
        cause: BindingObjectError,
    },
}

/// Check every declaration against the saved worktree before launching the
/// game. `directory` finds each binding's scene by its UUID.
pub fn validate_gameplay_bindings(
    root: &Path,
    bindings: &[GameplayBinding],
    linked: &LinkedScenes,
    directory: &SceneDirectory,
) -> Result<(), GameplayBindingError> {
    let mut additional_scenes = HashMap::new();
    for binding in bindings {
        let scene_error = |cause| GameplayBindingError::Scene {
            role: binding.role.clone(),
            scene: directory.describe(binding.scene),
            cause: Box::new(cause),
        };
        let path = directory.resolve(binding.scene).map_err(scene_error)?;
        let scene = if let Some(scene) = linked.get(path) {
            scene
        } else {
            match additional_scenes.entry(path) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(read_scene(root, path).map_err(scene_error)?)
                }
            }
        };
        binding
            .object_in(&scene.scene)
            .map_err(|cause| GameplayBindingError::Object {
                role: binding.role.clone(),
                scene: path.to_owned(),
                object: binding.object,
                cause,
            })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_defaults_bindings_and_rejects_duplicate_roles() {
        let parse = |text: &str| {
            crate::project::ProjectManifest::parse(Path::new("steelgum.json"), text.as_bytes())
        };
        let room = crate::scene_fixture::scene("scenes/room.json");
        let first = crate::scene_fixture::object("scenes/room.json", "first");
        let second = crate::scene_fixture::object("scenes/room.json", "second");
        let header = crate::project::test_manifest::HEADER;
        let legacy = parse(&format!(r#"{{{header},"name":"Room","scene":"{room}"}}"#)).unwrap();
        assert!(legacy.gameplay_bindings.is_empty());
        let duplicate = parse(&format!(
            r#"{{{header},"name":"Room","scene":"{room}","gameplay_bindings":[
            {{"scene":"{room}","role":"switch","object":"{first}"}},
            {{"scene":"{room}","role":"switch","object":"{second}"}}]}}"#
        ))
        .unwrap_err();
        assert!(duplicate.to_string().contains("unique within each scene"));
    }

    #[test]
    fn reports_missing_and_incompatible_bindings_in_other_scenes() {
        let worktree = tempfile::tempdir().unwrap();
        let root = worktree.path();
        std::fs::create_dir(root.join("scenes")).unwrap();
        let scene = r#"{"version":1,"objects":[{"id":"switch","center":[0,0,0],"size":[1,1,1],"color":[7,7,7],"solid":false}]}"#;
        for path in ["scenes/room.json", "scenes/other.json"] {
            std::fs::write(root.join(path), crate::scene_fixture::upgrade(scene, path)).unwrap();
        }
        let linked = LinkedScenes::load(root, Path::new("scenes/room.json")).unwrap();
        let directory = SceneDirectory::load(root).unwrap();
        let mut binding = GameplayBinding {
            scene: crate::scene_fixture::scene("scenes/other.json"),
            role: "door-switch".into(),
            object: crate::scene_fixture::object("scenes/other.json", "switch"),
            requirement: Some(ObjectRequirement::Passes(CollisionLayer::Movement)),
        };
        let validate = |binding: &GameplayBinding| {
            validate_gameplay_bindings(root, std::slice::from_ref(binding), &linked, &directory)
        };
        assert!(validate(&binding).is_ok());
        binding.requirement = Some(ObjectRequirement::Blocks(CollisionLayer::Movement));
        assert!(matches!(
            validate(&binding),
            Err(GameplayBindingError::Object {
                cause: BindingObjectError::MustBlock(CollisionLayer::Movement),
                ..
            })
        ));
        // The room's switch has another UUID than the other scene's.
        binding.object = crate::scene_fixture::object("scenes/room.json", "switch");
        assert!(matches!(
            validate(&binding),
            Err(GameplayBindingError::Object {
                cause: BindingObjectError::Missing,
                ..
            })
        ));
        binding.scene = crate::scene_fixture::scene("scenes/deleted.json");
        assert!(matches!(
            validate(&binding),
            Err(GameplayBindingError::Scene { .. })
        ));
    }
}

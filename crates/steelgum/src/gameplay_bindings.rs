//! Read-only references from gameplay roles to authored scene objects.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::project::{ProjectError, validate_relative};
use crate::scene_links::{LinkError, LinkedScenes, read_scene};
use crate::{Scene, SceneObject};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameplayBinding {
    pub scene: PathBuf,
    pub role: String,
    pub object: String,
    #[serde(default, skip_serializing_if = "ObjectRequirement::is_any")]
    pub requirement: ObjectRequirement,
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
        validate_relative(&binding.scene)?;
        if !crate::identity::valid_label(&binding.role)
            || !crate::identity::valid_label(&binding.object)
        {
            return Err(invalid(
                "gameplay binding role and object must be stable IDs",
            ));
        }
        if !roles.insert((&binding.scene, &binding.role)) {
            return Err(invalid(
                "gameplay binding roles must be unique within each scene",
            ));
        }
    }
    Ok(())
}

#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum ObjectRequirement {
    #[default]
    Any,
    Solid,
    NonSolid,
}

impl ObjectRequirement {
    fn is_any(&self) -> bool {
        *self == Self::Any
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Any => "Any object",
            Self::Solid => "Solid object",
            Self::NonSolid => "Non-solid object",
        }
    }
}

#[derive(Debug, Error)]
pub enum BindingObjectError {
    #[error("object is missing")]
    Missing,
    #[error("object must be solid")]
    MustBeSolid,
    #[error("object must be non-solid")]
    MustBeNonSolid,
}

impl GameplayBinding {
    pub fn object_in<'a>(&self, scene: &'a Scene) -> Result<&'a SceneObject, BindingObjectError> {
        let object = scene
            .object(&self.object)
            .ok_or(BindingObjectError::Missing)?;
        match self.requirement {
            ObjectRequirement::Solid if !object.solid => Err(BindingObjectError::MustBeSolid),
            ObjectRequirement::NonSolid if object.solid => Err(BindingObjectError::MustBeNonSolid),
            _ => Ok(object),
        }
    }
}

#[derive(Debug, Error)]
pub enum GameplayBindingError {
    #[error("gameplay binding {role:?} could not load {scene}")]
    Scene {
        role: String,
        scene: PathBuf,
        #[source]
        cause: Box<LinkError>,
    },
    #[error("gameplay binding {role:?} in {scene} references {object:?}")]
    Object {
        role: String,
        scene: PathBuf,
        object: String,
        #[source]
        cause: BindingObjectError,
    },
}

/// Check every declaration against the saved worktree before launching the game.
pub fn validate_gameplay_bindings(
    root: &Path,
    bindings: &[GameplayBinding],
    linked: &LinkedScenes,
) -> Result<(), GameplayBindingError> {
    let mut additional_scenes = HashMap::new();
    for binding in bindings {
        let scene = if let Some(scene) = linked.get(&binding.scene) {
            scene
        } else {
            match additional_scenes.entry(binding.scene.as_path()) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let scene = read_scene(root, &binding.scene).map_err(|cause| {
                        GameplayBindingError::Scene {
                            role: binding.role.clone(),
                            scene: binding.scene.clone(),
                            cause: Box::new(cause),
                        }
                    })?;
                    entry.insert(scene)
                }
            }
        };
        binding
            .object_in(&scene.scene)
            .map_err(|cause| GameplayBindingError::Object {
                role: binding.role.clone(),
                scene: binding.scene.clone(),
                object: binding.object.clone(),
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
        let legacy = parse(r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Room","scene":"room.json"}"#).unwrap();
        assert!(legacy.gameplay_bindings.is_empty());
        let duplicate = parse(
            r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Room","scene":"room.json","gameplay_bindings":[
            {"scene":"room.json","role":"switch","object":"first"},
            {"scene":"room.json","role":"switch","object":"second"}]}"#,
        )
        .unwrap_err();
        assert!(duplicate.to_string().contains("unique within each scene"));
    }

    #[test]
    fn reports_missing_and_incompatible_bindings_in_other_scenes() {
        let worktree = tempfile::tempdir().unwrap();
        let root = worktree.path();
        let scene = r#"{"version":1,"objects":[{"id":"switch","center":[0,0,0],"size":[1,1,1],"color":[7,7,7],"solid":false}]}"#;
        for path in ["room.json", "other.json"] {
            std::fs::write(root.join(path), crate::scene_fixture::upgrade(scene, path)).unwrap();
        }
        let linked = LinkedScenes::load(root, Path::new("room.json")).unwrap();
        let mut binding = GameplayBinding {
            scene: "other.json".into(),
            role: "door-switch".into(),
            object: "switch".into(),
            requirement: ObjectRequirement::NonSolid,
        };
        assert!(validate_gameplay_bindings(root, &[binding.clone()], &linked).is_ok());
        binding.requirement = ObjectRequirement::Solid;
        assert!(matches!(
            validate_gameplay_bindings(root, &[binding.clone()], &linked),
            Err(GameplayBindingError::Object {
                cause: BindingObjectError::MustBeSolid,
                ..
            })
        ));
        binding.object = "renamed-switch".into();
        assert!(matches!(
            validate_gameplay_bindings(root, &[binding.clone()], &linked),
            Err(GameplayBindingError::Object {
                cause: BindingObjectError::Missing,
                ..
            })
        ));
        binding.scene = "deleted.json".into();
        assert!(matches!(
            validate_gameplay_bindings(root, &[binding], &linked),
            Err(GameplayBindingError::Scene { .. })
        ));
    }
}

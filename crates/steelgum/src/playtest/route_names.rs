//! The paths and labels a route's UUIDs name, for a run.
//!
//! A route stores every scene and object by UUID. A running game reports
//! scenes by path and objects by label, so the runner and the playtest job
//! turn the route's UUIDs into those through the project index once, before
//! they compare anything.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::PlaytestError;
use crate::identity::Uuid;
use crate::identity::index::ProjectIndex;
use crate::references::IdKind;

/// Every scene and object UUID in a project with its path or label.
#[derive(Clone, Debug, Default)]
pub struct RouteNames {
    scenes: BTreeMap<Uuid, PathBuf>,
    objects: BTreeMap<Uuid, (PathBuf, String)>,
}

impl RouteNames {
    /// Read the scenes and objects of the project at `root`.
    pub fn load(root: &Path) -> Result<Self, PlaytestError> {
        let index = ProjectIndex::load(root).map_err(|source| PlaytestError::Index { source })?;
        let mut names = Self::default();
        for record in index.records() {
            let Some(uuid) = record.uuid else {
                continue;
            };
            match (record.kind, &record.scene) {
                (IdKind::Scene, _) => names.add_scene(uuid, PathBuf::from(&record.label)),
                (IdKind::Object, Some(scene)) => {
                    names.add_object(uuid, scene.clone(), record.label.clone());
                }
                _ => {}
            }
        }
        Ok(names)
    }

    /// Name a scene, for routes checked without a project on disk.
    pub fn add_scene(&mut self, uuid: Uuid, path: PathBuf) {
        self.scenes.insert(uuid, path);
    }

    /// Name an object or group in a scene.
    pub fn add_object(&mut self, uuid: Uuid, scene: PathBuf, label: String) {
        self.objects.insert(uuid, (scene, label));
    }

    /// The project-relative path of the scene with this UUID.
    pub fn scene(&self, uuid: Uuid) -> Result<&Path, PlaytestError> {
        self.scenes.get(&uuid).map(PathBuf::as_path).ok_or_else(|| {
            PlaytestError::Invalid(format!(
                "the route names scene {uuid}, which no scene file has"
            ))
        })
    }

    /// The scene and label of the object or group with this UUID.
    pub fn object(&self, uuid: Uuid) -> Result<(&Path, &str), PlaytestError> {
        self.objects
            .get(&uuid)
            .map(|(scene, label)| (scene.as_path(), label.as_str()))
            .ok_or_else(|| {
                PlaytestError::Invalid(format!(
                    "the route names object {uuid}, which no scene defines"
                ))
            })
    }
}

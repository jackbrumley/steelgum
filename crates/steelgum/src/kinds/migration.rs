//! Migration steps and what they may consult: the document's path and the
//! project UUID every derived record UUID needs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::identity::Uuid;

/// One migration step: it rewrites a document of version `from` into the
/// shape of version `from + 1`. The registry then sets `version` itself,
/// and `kind` when version `from + 1` stores the full header.
#[derive(Clone, Copy)]
pub struct Migration {
    pub from: u32,
    pub upgrade: fn(&mut Value, &MigrationContext<'_>) -> Result<(), String>,
}

/// What a migration step may consult besides the document.
///
/// The project UUID lets a step derive the same record UUIDs as the rest of
/// the project. The label index tells a step which scene defines an object
/// label, for a reference that names an object without its scene.
#[derive(Clone, Copy, Debug)]
pub struct MigrationContext<'a> {
    /// The document's project-relative path: the scope of its records' labels.
    pub document: &'a Path,
    /// The project's UUID from `steelgum.json`, the namespace of every UUID
    /// a step derives. `None` for per-user files, which belong to no project.
    /// Private so that every step reads it through [`Self::project`], which
    /// refuses a missing one.
    project: Option<Uuid>,
    /// The object and group labels of every scene, before the upgrade.
    /// Private so that every step reads it through [`Self::labels`].
    labels: Option<&'a LabelIndex>,
}

impl<'a> MigrationContext<'a> {
    /// The context of a document in the project with this UUID.
    pub fn in_project(document: &'a Path, project: Uuid) -> Self {
        Self {
            document,
            project: Some(project),
            labels: None,
        }
    }

    /// The same context with the project's scene labels, which the project
    /// upgrade and the history checks give.
    pub fn with_labels(mut self, labels: &'a LabelIndex) -> Self {
        self.labels = Some(labels);
        self
    }

    /// The context of a document that belongs to no project, such as a
    /// per-user file. Steps that derive UUIDs refuse it.
    pub fn without_project(document: &'a Path) -> Self {
        Self {
            document,
            project: None,
            labels: None,
        }
    }

    /// The project UUID a step derives record UUIDs from. A project without
    /// one cannot be upgraded: its records would get UUIDs that differ on
    /// every branch.
    pub fn project(&self) -> Result<Uuid, String> {
        self.project.ok_or_else(|| {
            "the project has no \"uuid\" in steelgum.json, so no record UUID can be derived. Commit a project UUID first".to_owned()
        })
    }
}

impl<'a> MigrationContext<'a> {
    /// The scene labels a step looks an object up in. Only the project
    /// upgrade and the history checks have them.
    pub fn labels(&self) -> Result<&'a LabelIndex, String> {
        self.labels.ok_or_else(|| {
            "this step needs the labels of every scene, which only `steelgum --upgrade-project` reads".to_owned()
        })
    }
}

/// The object and group labels each scene file defines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabelIndex {
    scenes: BTreeMap<PathBuf, BTreeSet<String>>,
}

impl LabelIndex {
    /// Record that the scene at `scene` defines `label`.
    pub fn add(&mut self, scene: &Path, label: &str) {
        self.scenes
            .entry(scene.to_owned())
            .or_default()
            .insert(label.to_owned());
    }

    pub fn defines(&self, scene: &Path, label: &str) -> bool {
        self.scenes
            .get(scene)
            .is_some_and(|labels| labels.contains(label))
    }

    /// Every scene that defines `label`, in path order.
    pub fn scenes_defining(&self, label: &str) -> Vec<&Path> {
        self.scenes
            .iter()
            .filter(|(_, labels)| labels.contains(label))
            .map(|(scene, _)| scene.as_path())
            .collect()
    }
}

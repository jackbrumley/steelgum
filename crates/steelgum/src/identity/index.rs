//! The project index: every record with its label, UUID, kind and place,
//! every reference, and the lookup of a record by label or UUID.
//!
//! The index is built from the typed traversal in `references/scan.rs`,
//! which stays the only walker of the authored model.

use std::path::{Path, PathBuf};

use serde::Serialize;
use thiserror::Error;

use super::{Lookup, Uuid};
use crate::references::{IdKind, Problem, Reference, ReferenceError, scan_project};

/// Where the labels of one kind of record are unique.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelScope {
    /// One label space for the whole project.
    Project,
    /// One label space per scene.
    Scene,
}

/// Where a record of one kind keeps its UUID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UuidStorage {
    /// A key, not a record: schema and field keys, choice values, settings
    /// and event keys. It has no UUID.
    Key,
    /// A `uuid` member beside the record's `id` in its entry.
    Entry,
    /// A top-level `uuid` in a file of a Steelgum versioned JSON format.
    File,
    /// A `.uid` sidecar file beside a file of any other format.
    Sidecar,
}

/// How the identity rules treat one kind of ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindIdentity {
    pub storage: UuidStorage,
    pub scope: LabelScope,
    /// What one record of the kind is, for messages.
    pub noun: &'static str,
}

impl KindIdentity {
    /// Whether records of this kind get a UUID.
    pub fn has_uuid(self) -> bool {
        self.storage != UuidStorage::Key
    }
}

/// The identity rules for every kind of ID. The match has no wildcard, so a
/// new [`IdKind`] cannot compile without a decision here.
pub fn kind_identity(kind: IdKind) -> KindIdentity {
    use LabelScope::{Project, Scene};
    use UuidStorage::{Entry, File, Key, Sidecar};
    let (storage, scope, noun) = match kind {
        IdKind::Object => (Entry, Scene, "scene object or group"),
        IdKind::Material => (Entry, Project, "surface material"),
        IdKind::Scene => (File, Project, "scene file"),
        IdKind::Asset => (Sidecar, Project, "project file"),
        IdKind::PreviewModel => (File, Project, "preview model file"),
        IdKind::InputAction => (Entry, Project, "input action"),
        IdKind::InputContext => (Entry, Project, "input context"),
        IdKind::Screen => (Entry, Project, "screen"),
        IdKind::ScreenAction => (Key, Project, "screen action"),
        IdKind::HudValue => (Key, Project, "HUD value key"),
        IdKind::ObjectProperty => (Key, Project, "object property declaration"),
        IdKind::GameSetting => (Key, Project, "game setting"),
        IdKind::GameplayRole => (Key, Scene, "gameplay binding role"),
        IdKind::DataDocument => (Key, Project, "data document"),
    };
    KindIdentity {
        storage,
        scope,
        noun,
    }
}

/// One record a project defines.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Record {
    pub kind: IdKind,
    /// The readable `id`, or the project-relative path of a file.
    pub label: String,
    /// `None` until the record's format stores a UUID, and always `None`
    /// for kinds without one (see [`kind_identity`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<Uuid>,
    /// The scene whose label space holds the record, for kinds whose labels
    /// are unique per scene.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    /// The project-relative file that defines the record.
    pub file: PathBuf,
    /// A JSON Pointer to the record's label, or empty for a whole file.
    pub pointer: String,
}

impl Record {
    /// The record a definition declares. `None` for a reference or an
    /// untyped match, which declare nothing.
    fn from_definition(definition: &Reference) -> Option<Self> {
        let kind = definition.target?;
        if !definition.kind.is_definition() {
            return None;
        }
        // A definition lies in the one scene that declares it. Only a
        // reference, such as a playtest object, can name several scenes.
        let scene = match (kind_identity(kind).scope, definition.scenes.as_slice()) {
            (LabelScope::Scene, [scene]) => Some(scene.clone()),
            _ => None,
        };
        Some(Self {
            kind,
            label: definition.id.clone(),
            uuid: definition.uuid,
            scene,
            file: definition.file.clone(),
            pointer: definition.pointer.clone(),
        })
    }
}

/// Why a lookup found no single record.
#[derive(Debug, Error, PartialEq)]
pub enum ResolveError {
    #[error(
        "{} labels are unique in the whole project, so the lookup takes no scene",
        noun(.kind)
    )]
    SceneNotAScope { kind: IdKind },
    #[error("no record in the project has the UUID {0}")]
    UnknownUuid(Uuid),
    #[error("{uuid} is a {}, not a {}", noun(.found), noun(.expected))]
    WrongKind {
        uuid: Uuid,
        expected: IdKind,
        found: IdKind,
    },
    #[error("{uuid} is in {}, not in {}", place(.found), .scene.display())]
    OutsideScene {
        uuid: Uuid,
        scene: PathBuf,
        found: Option<PathBuf>,
    },
    #[error("no {} is labelled {label:?} in {searched}", noun(.kind))]
    UnknownLabel {
        label: String,
        kind: IdKind,
        searched: String,
    },
    #[error(
        "{label:?} matches {} {} records: {}. Give the scene or the UUID",
        .candidates.len(),
        noun(.kind),
        describe(.candidates)
    )]
    Ambiguous {
        label: String,
        kind: IdKind,
        candidates: Vec<Record>,
    },
}

/// Every record and reference in a project.
#[derive(Clone, Debug)]
pub struct ProjectIndex {
    records: Vec<Record>,
    references: Vec<Reference>,
    problems: Vec<Problem>,
}

impl ProjectIndex {
    /// Index the project at `root`. Files that fail to load are listed in
    /// [`ProjectIndex::problems`], and the records in them are missing.
    pub fn load(root: &Path) -> Result<Self, ReferenceError> {
        let scan = scan_project(root)?;
        Ok(Self::from_scan(scan.references, scan.problems))
    }

    /// Split a scan into records and references, each ordered by file and
    /// pointer.
    fn from_scan(found: Vec<Reference>, problems: Vec<Problem>) -> Self {
        let (definitions, mut references): (Vec<_>, Vec<_>) = found
            .into_iter()
            .partition(|reference| reference.kind.is_definition());
        let mut records: Vec<Record> = definitions
            .iter()
            .filter_map(Record::from_definition)
            .collect();
        records.sort_by(|a, b| (&a.file, &a.pointer).cmp(&(&b.file, &b.pointer)));
        references.sort_by(|a, b| (&a.file, &a.pointer).cmp(&(&b.file, &b.pointer)));
        Self {
            records,
            references,
            problems,
        }
    }

    /// Every record, ordered by file and pointer.
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// Every typed reference, ordered by file and pointer.
    pub fn references(&self) -> &[Reference] {
        &self.references
    }

    /// Files that could not be read or parsed.
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }

    /// The one record of `kind` that `lookup` names.
    ///
    /// A UUID must belong to a record of `kind`, and to `scene` when one is
    /// given. A label is looked up among records of `kind` in `scene`, or in
    /// every scene when `scene` is `None`. `scene` is only valid for kinds
    /// whose labels are unique per scene.
    pub fn resolve(
        &self,
        lookup: &Lookup,
        kind: IdKind,
        scene: Option<&Path>,
    ) -> Result<&Record, ResolveError> {
        if scene.is_some() && kind_identity(kind).scope == LabelScope::Project {
            return Err(ResolveError::SceneNotAScope { kind });
        }
        match lookup {
            Lookup::Uuid(uuid) => self.resolve_uuid(*uuid, kind, scene),
            Lookup::Label(label) => self.resolve_label(label, kind, scene),
        }
    }

    fn resolve_uuid(
        &self,
        uuid: Uuid,
        kind: IdKind,
        scene: Option<&Path>,
    ) -> Result<&Record, ResolveError> {
        let record = self
            .records
            .iter()
            .find(|record| record.uuid == Some(uuid))
            .ok_or(ResolveError::UnknownUuid(uuid))?;
        if record.kind != kind {
            return Err(ResolveError::WrongKind {
                uuid,
                expected: kind,
                found: record.kind,
            });
        }
        if let Some(scene) = scene
            && record.scene.as_deref() != Some(scene)
        {
            return Err(ResolveError::OutsideScene {
                uuid,
                scene: scene.to_owned(),
                found: record.scene.clone(),
            });
        }
        Ok(record)
    }

    fn resolve_label(
        &self,
        label: &str,
        kind: IdKind,
        scene: Option<&Path>,
    ) -> Result<&Record, ResolveError> {
        let matches: Vec<&Record> = self
            .records
            .iter()
            .filter(|record| {
                record.kind == kind
                    && record.label == label
                    && scene.is_none_or(|scene| record.scene.as_deref() == Some(scene))
            })
            .collect();
        match matches.as_slice() {
            [record] => Ok(record),
            [] => Err(ResolveError::UnknownLabel {
                label: label.to_owned(),
                kind,
                searched: searched(kind, scene),
            }),
            _ => Err(ResolveError::Ambiguous {
                label: label.to_owned(),
                kind,
                candidates: matches.into_iter().cloned().collect(),
            }),
        }
    }
}

fn noun(kind: &IdKind) -> &'static str {
    kind_identity(*kind).noun
}

fn place(scene: &Option<PathBuf>) -> String {
    match scene {
        Some(scene) => scene.display().to_string(),
        None => "no scene".to_owned(),
    }
}

/// The label space a lookup searched, for messages.
fn searched(kind: IdKind, scene: Option<&Path>) -> String {
    match (kind_identity(kind).scope, scene) {
        (LabelScope::Scene, Some(scene)) => scene.display().to_string(),
        (LabelScope::Scene, None) => "any scene".to_owned(),
        (LabelScope::Project, _) => "the project".to_owned(),
    }
}

/// Each candidate's file and UUID, for messages.
fn describe(candidates: &[Record]) -> String {
    let described: Vec<String> = candidates
        .iter()
        .map(|record| match record.uuid {
            Some(uuid) => format!("{} ({uuid})", record.file.display()),
            None => format!("{} (no UUID yet)", record.file.display()),
        })
        .collect();
    described.join(", ")
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;

//! Find every place a project names a stable ID, and rename an ID safely.
//!
//! The search walks the typed authored model rather than the text: scenes,
//! `steelgum.json`, `materials.json` and playtest routes are parsed with the
//! same types the engine loads, and each reference is reported with its file,
//! its JSON Pointer and what kind of reference it is. Game data registered in
//! `data_documents`, and the game-owned parts of playtest routes, have no
//! Steelgum types, so exact string matches there are reported separately as
//! untyped matches. Game code files are searched for string literals equal
//! to the ID, reported as code warnings. A file that fails to load is
//! reported as a problem rather than skipped.
//!
//! [`rename_id`] uses the same search through [`Index::report`], so a rename
//! rewrites exactly the typed references [`find_references`] lists, and
//! [`dangling_references`] uses it to find what a scene delete would leave
//! naming a missing object.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::identity::index::kind_identity;
use crate::identity::{Lookup, Uuid};
use steelgum_platform::error_chain::ErrorChain;

pub(crate) mod code;
mod deleted;
mod files;
mod kinds;
mod rename;
mod scan;
mod untyped;

pub use code::CodeReference;
pub use deleted::{Dangling, dangling_references};
pub use files::{CodeSearched, Searched};
pub use kinds::{IdKind, RefKind};
pub use rename::{
    Change, FileChange, RenamePlan, RenameRequest, RenameScenes, RenamedRecord, rename_id,
};

use files::SearchedFiles;

/// One place a file names an ID, or defines it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Reference {
    /// The ID or project-relative path named.
    pub id: String,
    /// The project-relative file holding the reference.
    pub file: PathBuf,
    /// An RFC 6901 JSON Pointer to the value, or to the key when `key` is set.
    pub pointer: String,
    pub kind: RefKind,
    /// A short human description of `kind`, such as "group member".
    pub label: &'static str,
    /// What the ID names. `None` for an untyped match in game data.
    pub target: Option<IdKind>,
    /// The UUID of the record this place defines, or the UUID a reference
    /// stores: input contexts and actions, screens, buttons, HUD labels,
    /// surface materials, and files with a `.uid` sidecar. `None` for
    /// records whose format stores no UUID yet and for references by label
    /// (see `docs/data-formats.md`). A reference that stores a UUID reports
    /// its target's label as `id`, and a rename leaves it unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<Uuid>,
    /// The scenes whose ID space holds a referenced object or group: one
    /// scene, or every scene a playtest route can reach. Empty for an object
    /// reference that applies to every scene, such as `editor_only_objects`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<PathBuf>,
    /// The ID is an object key, such as a structure's per-piece density.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
    /// In a scene file, the object or group whose entry holds the reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
}

/// A file that could not be searched, with the reason.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Problem {
    pub file: PathBuf,
    pub message: String,
}

/// What to look for.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    /// A label, a project-relative path for scenes and files, or a record's
    /// UUID. A UUID finds that one record and every reference to it.
    pub id: String,
    /// Only references to this kind of ID. Untyped and code matches are always kept.
    #[serde(default)]
    pub kind: Option<IdKind>,
    /// Only object and group references in this scene's ID space, plus
    /// those that apply to every scene. Other kinds are unaffected.
    #[serde(default)]
    pub scene: Option<PathBuf>,
    /// List every code file searched, not only their count and the matches.
    #[serde(default)]
    pub verbose: bool,
}

/// The object and group ID spaces a search keeps.
#[derive(Clone, Debug)]
enum Scenes {
    Every,
    /// These scenes' spaces, plus references that apply to every scene.
    Only(BTreeSet<PathBuf>),
}

/// What [`Index::report`] looks for: a [`Query`], or a rename's or a
/// delete's own question, which may cover several scenes.
#[derive(Clone, Debug)]
struct Search {
    /// The label: what references by label, untyped data and code spell.
    id: String,
    /// The one record a search by UUID names. A place that stores a UUID
    /// matches by it; a place that names a label matches `id` in scope.
    uuid: Option<Uuid>,
    kind: Option<IdKind>,
    scenes: Scenes,
}

impl Search {
    /// A search by label, in `scenes`.
    fn label(id: &str, kind: Option<IdKind>, scenes: Scenes) -> Self {
        Self {
            id: id.to_owned(),
            uuid: None,
            kind,
            scenes,
        }
    }
}

/// Every definition and reference of one ID.
#[derive(Clone, Debug, Serialize)]
pub struct ReferenceReport {
    /// The label searched for: the query's, or the label of the record a
    /// UUID names.
    pub id: String,
    /// The record's UUID: the query's, or the one UUID every definition of
    /// the label shares. `None` when the label names several records or
    /// one without a UUID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<Uuid>,
    pub definitions: Vec<Reference>,
    pub references: Vec<Reference>,
    /// Exact string matches in data Steelgum has no types for. They may or
    /// may not mean this ID.
    pub untyped: Vec<Reference>,
    /// Game code lines that spell the ID as a string literal. A rename
    /// cannot change them, so they warn that the code must be ported.
    pub code: Vec<CodeReference>,
    /// Files that could not be searched.
    pub problems: Vec<Problem>,
    pub searched: Searched,
}

#[derive(Debug, Error)]
pub enum ReferenceError {
    #[error(transparent)]
    Project(#[from] crate::project::ProjectError),
    #[error("the project has no steelgum.json")]
    NoManifest,
    #[error("{0}")]
    Invalid(String),
    #[error(
        "these files could not be loaded and may hold references, so nothing was renamed:\n{0}"
    )]
    Unreadable(String),
    #[error("{0} changed since it was read. Run the rename again")]
    Stale(PathBuf),
    #[error("could not write {path}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Find every definition of and reference to `query.id`, a label or a
/// UUID, in the project at `root`.
pub fn find_references(root: &Path, query: &Query) -> Result<ReferenceReport, ReferenceError> {
    let lookup = Lookup::parse(&query.id)
        .map_err(|error| ReferenceError::Invalid(ErrorChain(&error).to_string()))?;
    let scenes = match &query.scene {
        Some(scene) => Scenes::Only(BTreeSet::from([scene.clone()])),
        None => Scenes::Every,
    };
    let index = Index::load(root)?;
    let search = match lookup {
        Lookup::Label(label) => Search::label(&label, query.kind, scenes),
        Lookup::Uuid(uuid) => index.search_uuid(uuid, query.kind, &scenes)?,
    };
    Ok(index.report(&search, query.verbose))
}

/// A project's searched files and their typed references, read once so a
/// rename can ask several questions of the same text.
struct Index {
    root: PathBuf,
    files: SearchedFiles,
    typed: Vec<Reference>,
    problems: Vec<Problem>,
}

impl Index {
    fn load(root: &Path) -> Result<Self, ReferenceError> {
        Ok(Self::of(root, SearchedFiles::load(root)?))
    }

    /// The index of files already loaded, possibly with edited text.
    fn of(root: &Path, files: SearchedFiles) -> Self {
        let (typed, scan_problems) = scan::scan(&files);
        let mut problems = files.problems.clone();
        problems.extend(scan_problems);
        Self {
            root: root.to_owned(),
            files,
            typed,
            problems,
        }
    }

    /// The one search behind [`find_references`], [`rename_id`] and
    /// [`dangling_references`]. `verbose` lists every code file searched.
    fn report(&self, search: &Search, verbose: bool) -> ReferenceReport {
        let (mut definitions, mut references) = self.typed(search);
        definitions.extend(
            self.files
                .file_definition(&self.root, &search.id)
                .filter(|reference| search.keeps(reference)),
        );
        definitions.sort_by(order);
        references.sort_by(order);
        let (mut untyped, data_problems) = untyped::matches(&self.files, &self.typed, &search.id);
        untyped.sort_by(order);
        let code: Vec<CodeReference> = (self.files.code.iter())
            .flat_map(|(file, text)| code::matches(file, text, &search.id))
            .collect();
        let mut problems = self.problems.clone();
        problems.extend(data_problems);
        problems.sort_by(|a, b| a.file.cmp(&b.file));
        let uuids: BTreeSet<Option<Uuid>> = (definitions.iter())
            .map(|definition| definition.uuid)
            .collect();
        let uuid = match (
            search.uuid,
            uuids.into_iter().collect::<Vec<_>>().as_slice(),
        ) {
            (Some(uuid), _) => Some(uuid),
            (None, [only]) => *only,
            (None, _) => None,
        };
        ReferenceReport {
            id: search.id.clone(),
            uuid,
            definitions,
            references,
            untyped,
            searched: self.files.searched(&code, verbose),
            code,
            problems,
        }
    }

    /// The typed definitions and references `search` keeps, unsorted.
    fn typed(&self, search: &Search) -> (Vec<Reference>, Vec<Reference>) {
        self.typed
            .iter()
            .filter(|reference| search.matches(reference))
            .cloned()
            .partition(|reference| reference.kind.is_definition())
    }

    /// The search for the one record `uuid` names: its label, kind and,
    /// for an object or group, its scene.
    fn search_uuid(
        &self,
        uuid: Uuid,
        kind: Option<IdKind>,
        scenes: &Scenes,
    ) -> Result<Search, ReferenceError> {
        let typed = (self.typed.iter())
            .find(|reference| reference.kind.is_definition() && reference.uuid == Some(uuid))
            .and_then(|definition| {
                Some((
                    definition.id.clone(),
                    definition.target?,
                    definition.file.clone(),
                ))
            });
        let file = || {
            let path = self.files.identified.as_ref()?.path(uuid).ok()?;
            Some((
                path.to_string_lossy().into_owned(),
                IdKind::Asset,
                path.to_owned(),
            ))
        };
        let (label, found, file) = typed.or_else(file).ok_or_else(|| {
            ReferenceError::Invalid(format!("no record in the project has the UUID {uuid}"))
        })?;
        if let Some(kind) = kind.filter(|kind| *kind != found) {
            return Err(ReferenceError::Invalid(format!(
                "{uuid} is a {}, not a {}",
                kind_identity(found).noun,
                kind_identity(kind).noun
            )));
        }
        let scenes = match found {
            IdKind::Object => {
                if let Scenes::Only(only) = scenes
                    && !only.contains(&file)
                {
                    return Err(ReferenceError::Invalid(format!(
                        "{uuid} is in {}, not in {}",
                        file.display(),
                        path_list(only)
                    )));
                }
                Scenes::Only(BTreeSet::from([file]))
            }
            _ => Scenes::Every,
        };
        Ok(Search {
            id: label,
            uuid: Some(uuid),
            kind: Some(found),
            scenes,
        })
    }

    /// The scenes that define an object or group `id`.
    fn defining_scenes(&self, id: &str) -> BTreeSet<PathBuf> {
        let everywhere = Search::label(id, Some(IdKind::Object), Scenes::Every);
        let (definitions, _) = self.typed(&everywhere);
        definitions
            .into_iter()
            .map(|definition| definition.file)
            .collect()
    }
}

/// Every typed definition and reference in the project at `root`, and the
/// files that could not be read, for the identity index.
///
/// Besides the definitions the typed scan finds, every loaded scene file and
/// every existing project file that a reference names is a definition. Paths
/// that tell Steelgum where to look, such as `data_documents[].path`, are
/// locations rather than references, so they make no file a record.
pub(crate) fn scan_project(root: &Path) -> Result<ProjectScan, ReferenceError> {
    scan_index(Index::load(root)?)
}

/// [`scan_project`], with every authored file the scan read: the manifest,
/// scenes, `materials.json`, playtest routes and data documents.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn scan_project_files(
    root: &Path,
) -> Result<(ProjectScan, Vec<PathBuf>), ReferenceError> {
    let index = Index::load(root)?;
    let read = index.files.read_paths();
    Ok((scan_index(index)?, read))
}

fn scan_index(index: Index) -> Result<ProjectScan, ReferenceError> {
    let Index {
        root,
        files,
        typed: mut found,
        problems,
    } = index;
    let mut named: BTreeSet<String> = BTreeSet::new();
    named.extend(
        found
            .iter()
            .filter(|reference| {
                reference.target == Some(IdKind::Asset)
                    && reference.kind != RefKind::DataDocumentFile
            })
            .map(|reference| reference.id.clone()),
    );
    let file_definitions: Vec<Reference> = named
        .iter()
        .filter_map(|path| files.file_definition(&root, path))
        .collect();
    found.extend(file_definitions);
    Ok(ProjectScan {
        references: found,
        problems,
    })
}

/// The result of [`scan_project`].
pub(crate) struct ProjectScan {
    /// Definitions and references, in no particular order.
    pub references: Vec<Reference>,
    pub problems: Vec<Problem>,
}

impl Search {
    /// Whether a typed place names what the search looks for. A place that
    /// stores a UUID matches a search by UUID exactly; any other place
    /// matches the label within the search's kind and scenes.
    fn matches(&self, reference: &Reference) -> bool {
        match (self.uuid, reference.uuid) {
            (Some(wanted), Some(stored)) => wanted == stored,
            _ => reference.id == self.id && self.keeps(reference),
        }
    }

    fn keeps(&self, reference: &Reference) -> bool {
        let Some(target) = reference.target else {
            return true;
        };
        if self.kind.is_some_and(|kind| kind != target) {
            return false;
        }
        match (&self.scenes, target) {
            (Scenes::Only(scenes), IdKind::Object) => {
                reference.scenes.is_empty()
                    || reference.scenes.iter().any(|scene| scenes.contains(scene))
            }
            _ => true,
        }
    }
}

/// Paths for a message, such as `scenes/a.json, scenes/b.json`.
fn path_list<'a>(paths: impl IntoIterator<Item = &'a PathBuf>) -> String {
    let names: Vec<String> = paths
        .into_iter()
        .map(|path| path.display().to_string())
        .collect();
    names.join(", ")
}

fn order(a: &Reference, b: &Reference) -> std::cmp::Ordering {
    (&a.file, &a.pointer).cmp(&(&b.file, &b.pointer))
}

/// Escape one JSON Pointer reference token.
pub(crate) fn token(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

#[cfg(test)]
#[path = "references_tests.rs"]
mod tests;

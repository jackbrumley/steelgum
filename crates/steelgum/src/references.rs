//! Find every place a project names a stable ID, and rename an ID safely.
//!
//! The search walks the typed authored model rather than the text: scenes,
//! `steelgum.json`, `materials.json` and playtest routes are parsed with the
//! same types the engine loads, and each reference is reported with its file,
//! its JSON Pointer and what kind of reference it is. Game data registered in
//! `data_documents`, and the game-owned parts of playtest routes, have no
//! Steelgum types, so exact string matches there are reported separately as
//! untyped matches. A file that fails to load is reported as a problem rather
//! than skipped. Game source code is not searched.
//!
//! [`rename_id`] builds on the same traversal: it rewrites every typed
//! reference to an object, group or material in one validated edit.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

mod files;
mod kinds;
mod rename;
mod scan;
mod untyped;

pub use files::Searched;
pub use kinds::{IdKind, RefKind};
pub use rename::{FileChange, RenamePlan, RenameRequest, rename_id};

use files::ProjectFiles;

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
    /// The scene whose ID space holds a referenced object or group. `None`
    /// for an object reference that applies to every scene, such as
    /// `editor_only_objects`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    /// The ID is an object key, such as a structure's per-piece density.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
    /// In a scene file, the object or group whose entry holds the reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<String>,
}

/// A file that could not be searched, with the reason.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    pub file: PathBuf,
    pub message: String,
}

/// What to look for.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Query {
    pub id: String,
    /// Only references to this kind of ID. Untyped matches are always kept.
    #[serde(default)]
    pub kind: Option<IdKind>,
    /// Only object and group references in this scene's ID space, plus
    /// those that apply to every scene. Other kinds are unaffected.
    #[serde(default)]
    pub scene: Option<PathBuf>,
}

/// Every definition and reference of one ID.
#[derive(Clone, Debug, Serialize)]
pub struct ReferenceReport {
    pub id: String,
    pub definitions: Vec<Reference>,
    pub references: Vec<Reference>,
    /// Exact string matches in data Steelgum has no types for. They may or
    /// may not mean this ID.
    pub untyped: Vec<Reference>,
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
    #[error("could not write {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Find every definition of and reference to `query.id` in the project at `root`.
pub fn find_references(root: &Path, query: &Query) -> Result<ReferenceReport, ReferenceError> {
    if query.id.is_empty() {
        return Err(ReferenceError::Invalid("the ID to find is empty".into()));
    }
    let files = ProjectFiles::load(root)?;
    let mut problems = files.problems.clone();
    let (all, scan_problems) = scan::scan(&files);
    problems.extend(scan_problems);
    let (mut definitions, mut references): (Vec<_>, Vec<_>) = all
        .into_iter()
        .filter(|reference| reference.id == query.id && query.keeps(reference))
        .partition(|reference| reference.kind.is_definition());
    definitions.extend(
        files
            .file_definition(root, &query.id)
            .filter(|reference| query.keeps(reference)),
    );
    definitions.sort_by(order);
    references.sort_by(order);
    let (mut untyped, data_problems) = untyped::matches(&files, &query.id);
    untyped.sort_by(order);
    problems.extend(data_problems);
    problems.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(ReferenceReport {
        id: query.id.clone(),
        definitions,
        references,
        untyped,
        problems,
        searched: files.searched(),
    })
}

impl Query {
    fn keeps(&self, reference: &Reference) -> bool {
        let Some(target) = reference.target else {
            return true;
        };
        if self.kind.is_some_and(|kind| kind != target) {
            return false;
        }
        match (&self.scene, target) {
            (Some(scene), IdKind::Object) => reference.scene.as_ref().is_none_or(|of| of == scene),
            _ => true,
        }
    }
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

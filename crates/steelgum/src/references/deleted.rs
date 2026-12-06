//! What still names the objects or groups a scene edit deletes.
//!
//! A scene batch can only change its own scene, so a delete must find the
//! places in other documents, such as playtest routes, `steelgum.json` and
//! other scenes' exits, that would be left naming a missing object. It asks
//! [`Index::report`], the search `find_references` runs, of the project with
//! the scene's text as the edit leaves it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::files::SearchedFiles;
use super::{CodeReference, IdKind, Index, Problem, Reference, ReferenceError, Scenes, Search};
use crate::identity::Uuid;

/// The references a delete would leave without their object or group.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Dangling {
    /// Typed references whose object or group no scene they apply to would
    /// define. A delete refuses to write while any remain.
    pub references: Vec<Reference>,
    /// Exact string matches in game data, which may or may not mean the
    /// deleted IDs. Reported, never blocking.
    pub untyped: Vec<Reference>,
    /// Game code lines that spell a deleted ID as a string literal.
    pub code: Vec<CodeReference>,
    /// Files that could not be searched, so may hold references.
    pub problems: Vec<Problem>,
}

impl Dangling {
    /// Whether a delete can be written: nothing left dangling, and every
    /// file searched.
    pub fn is_clear(&self) -> bool {
        self.references.is_empty() && self.problems.is_empty()
    }
}

/// The references that would name a missing object or group once `scene`
/// holds `after`, for each of the `deleted` records, given by label and
/// UUID. A place that stores the UUID names that record whatever its
/// label; a place that names the label names it in its scenes.
pub fn dangling_references(
    root: &Path,
    scene: &Path,
    after: &str,
    deleted: &[(String, Uuid)],
) -> Result<Dangling, ReferenceError> {
    let mut files = SearchedFiles::load(root)?;
    files.set_scene(scene, after.to_owned());
    let index = Index::of(root, files);
    let mut dangling = Dangling::default();
    for (id, uuid) in deleted {
        let search = Search {
            id: id.clone(),
            uuid: Some(*uuid),
            kind: Some(IdKind::Object),
            scenes: Scenes::Only(BTreeSet::from([scene.to_owned()])),
        };
        let report = index.report(&search, false);
        let defining = index.defining_scenes(id);
        dangling.references.extend(
            (report.references.into_iter()).filter(|reference| !resolves(reference, &defining)),
        );
        dangling.untyped.extend(report.untyped);
        dangling.code.extend(report.code);
        dangling.problems.extend(report.problems);
    }
    // Every report repeats the files that could not be read.
    dangling.problems.sort();
    dangling.problems.dedup();
    Ok(dangling)
}

/// Whether a scene the reference applies to still defines its ID. A
/// reference that stores the deleted record's UUID never resolves. A
/// reference for every scene, such as an editor-only object, resolves while
/// any scene defines it.
fn resolves(reference: &Reference, defining: &BTreeSet<PathBuf>) -> bool {
    if reference.uuid.is_some() {
        return false;
    }
    if reference.scenes.is_empty() {
        return !defining.is_empty();
    }
    reference
        .scenes
        .iter()
        .any(|scene| defining.contains(scene))
}

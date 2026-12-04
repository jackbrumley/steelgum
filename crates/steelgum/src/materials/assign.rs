//! The scene text edit behind assigning a material to objects.

use std::collections::HashSet;

use std::path::Path;

use super::{MaterialError, MaterialLibrary};
use crate::scene_edit::{SceneEditError, object_range, raise_version};
use crate::{FIRST_MATERIAL_VERSION, Scene, SceneError};

/// Set or clear `material` on each listed object, returning the new text and the first ID.
///
/// Only the listed objects' entries are rewritten; every other line keeps its text.
pub(crate) fn assign(
    source: &str,
    scene: &Scene,
    ids: &[String],
    material: Option<&str>,
) -> Result<(String, String), SceneEditError> {
    let first = ids.first().ok_or(SceneEditError::NoObjects)?.clone();
    let mut ranges = Vec::with_capacity(ids.len());
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id.as_str()) {
            continue;
        }
        let range = object_range(source, scene, id)?;
        let mut object = scene
            .object(id)
            .ok_or_else(|| SceneEditError::MissingObject(id.clone()))?
            .clone();
        if object.material.as_deref() == material {
            continue;
        }
        object.material = material.map(str::to_owned);
        ranges.push((range, object));
    }
    if ranges.is_empty() {
        return Ok((source.to_owned(), first));
    }
    // Replace from the end so earlier offsets stay valid.
    ranges.sort_by_key(|((start, _), _)| std::cmp::Reverse(*start));
    let mut changed = source.to_owned();
    for ((start, end), object) in ranges {
        let replacement = serde_json::to_string(&object).map_err(SceneError::from)?;
        changed.replace_range(start..end, &replacement);
    }
    if material.is_some() {
        changed = raise_version(&changed, FIRST_MATERIAL_VERSION)?;
    }
    Ok((changed, first))
}

/// Check that the project's library defines `material` before objects use it.
pub(crate) fn require(worktree: &Path, material: &str) -> Result<(), MaterialError> {
    MaterialLibrary::load(worktree)?
        .and_then(|library| library.material(material).map(drop))
        .ok_or_else(|| MaterialError::Undefined(material.to_owned()))
}

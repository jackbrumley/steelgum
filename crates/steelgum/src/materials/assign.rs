//! The scene text edit behind assigning a material to objects.

use std::collections::HashSet;

use std::path::Path;

use super::{MaterialError, MaterialLibrary};
use crate::identity::Uuid;
use crate::scene_edit::SceneEditError;
use crate::scene_edit::splice::object_range;
use crate::{Scene, SceneError};

/// Set or clear `material` on each listed object, returning the new text and the first ID.
///
/// Only the listed objects' entries are rewritten; every other line keeps its text.
pub(crate) fn assign(
    source: &str,
    scene: &Scene,
    ids: &[String],
    material: Option<Uuid>,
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
        if object.material == material {
            continue;
        }
        object.material = material;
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
    Ok((changed, first))
}

/// The UUID of the material a tool argument names by label or UUID, which
/// the project's library must define before objects use it.
pub(crate) fn resolve(worktree: &Path, material: &str) -> Result<Uuid, MaterialError> {
    MaterialLibrary::load(worktree)?
        .and_then(|library| library.lookup(material).map(|found| found.uuid))
        .ok_or_else(|| MaterialError::Undefined(material.to_owned()))
}

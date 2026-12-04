//! Batches of scene edits, applied all or nothing against one scene revision.
//!
//! Agents and the editor describe a change as a list of [`SceneOp`]s: create,
//! duplicate, change and delete objects, and build, move and rotate groups.
//! [`apply_scene_ops`] applies the whole list to the scene text the caller
//! read, validates the result and writes it once, rejecting the write if the
//! file changed. Unchanged objects keep their exact text.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Deserializer};

use crate::json_text::Node;
use crate::object_properties::PropertyValue;
use crate::scene_edit::{SceneEditError, edit_scene};
use crate::{Behavior, Scene};

/// The most operations one batch may hold.
pub const MAX_SCENE_OPS: usize = 500;
const DEFAULT_COLOR: [u8; 3] = [131, 162, 202];

/// Typed property changes: a value sets a property and `None` removes it.
pub type PropertyChanges = BTreeMap<String, Option<PropertyValue>>;

/// One edit in a batch. IDs name objects or groups, which share one ID space.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SceneOp {
    CreateObject {
        id: String,
        name: Option<String>,
        center: [f32; 3],
        size: [f32; 3],
        color: Option<[u8; 3]>,
        /// Defaults to true.
        solid: Option<bool>,
        rotation: Option<[f32; 3]>,
        behavior: Option<Behavior>,
        #[serde(default)]
        properties: BTreeMap<String, PropertyValue>,
        /// A surface material ID from `materials.json`.
        material: Option<String>,
        /// A group to join.
        group: Option<String>,
    },
    /// Copy an object into the same group. Without an offset the copy sits
    /// beside the original along X.
    DuplicateObject {
        id: String,
        new_id: Option<String>,
        name: Option<String>,
        offset: Option<[f32; 3]>,
    },
    /// Change an object's fields. `rotation`, `behavior` or `material` set to null clears it.
    SetObject {
        id: String,
        name: Option<String>,
        center: Option<[f32; 3]>,
        size: Option<[f32; 3]>,
        color: Option<[u8; 3]>,
        solid: Option<bool>,
        #[serde(default, deserialize_with = "present")]
        rotation: Option<Option<[f32; 3]>>,
        #[serde(default, deserialize_with = "present")]
        behavior: Option<Option<Behavior>>,
        #[serde(default)]
        properties: PropertyChanges,
        #[serde(default, deserialize_with = "present")]
        material: Option<Option<String>>,
    },
    DeleteObject {
        id: String,
    },
    /// Group objects and groups, taking them out of their current groups.
    /// Without a parent, the group joins the parent its members shared.
    CreateGroup {
        id: Option<String>,
        name: Option<String>,
        members: Vec<String>,
        parent: Option<String>,
        #[serde(default)]
        properties: BTreeMap<String, PropertyValue>,
    },
    SetGroup {
        id: String,
        name: Option<String>,
        #[serde(default)]
        properties: PropertyChanges,
    },
    /// Move objects or groups into a group, or out of their groups with null.
    Assign {
        members: Vec<String>,
        group: Option<String>,
    },
    /// Remove a group. Its members join its parent.
    Ungroup {
        group: String,
    },
    /// Remove a group, its nested groups and every object inside them.
    DeleteGroup {
        group: String,
    },
    /// Copy a group and everything in it into the same parent. Without an
    /// offset the copy sits beside the original along X.
    DuplicateGroup {
        group: String,
        offset: Option<[f32; 3]>,
        name: Option<String>,
    },
    /// Move objects and groups, including everything in the groups.
    Move {
        ids: Vec<String>,
        offset: [f32; 3],
    },
    /// Turn objects and groups about a vertical axis. The pivot is world
    /// `[x, z]` and defaults to the centre of their combined bounds.
    Rotate {
        ids: Vec<String>,
        yaw_degrees: f32,
        pivot: Option<[f32; 2]>,
    },
}

// Keep an explicit null distinct from an omitted field.
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// The exact text on both sides of a batch and the IDs it touched.
#[derive(Debug)]
pub struct SceneOpsReceipt {
    pub before: String,
    pub after: String,
    pub created: Vec<String>,
    pub changed: Vec<String>,
    pub deleted: Vec<String>,
    /// The object or group the editor should select afterwards.
    pub select: Option<String>,
    /// Problems the batch did not cause but leaves in place, such as
    /// `steelgum.json` entries that still name a deleted object.
    pub warnings: Vec<String>,
}

/// Apply a batch to the scene text the caller read and write it once.
pub fn apply_scene_ops(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    ops: &[SceneOp],
) -> Result<SceneOpsReceipt, SceneEditError> {
    edit_scene(worktree, scene_path, expected, |source| {
        let receipt = plan_scene_ops(worktree, scene_path, source, ops)?;
        Ok((receipt.after.clone(), receipt))
    })
}

/// Run every check of [`apply_scene_ops`] on the scene text and return the
/// result without writing, for a dry run.
pub fn plan_scene_ops(
    worktree: &Path,
    scene_path: &Path,
    source: &str,
    ops: &[SceneOp],
) -> Result<SceneOpsReceipt, SceneEditError> {
    let (after, select) = apply_text(source, ops)?;
    let receipt = summarize(source, after, select)?;
    validate(worktree, scene_path, &receipt)?;
    Ok(SceneOpsReceipt {
        warnings: manifest_references(worktree, &receipt.deleted),
        ..receipt
    })
}

/// Apply a batch to scene text without touching the disk.
pub fn apply_text(
    source: &str,
    ops: &[SceneOp],
) -> Result<(String, Option<String>), SceneEditError> {
    if ops.is_empty() || ops.len() > MAX_SCENE_OPS {
        return Err(SceneEditError::Batch(format!(
            "send 1 to {MAX_SCENE_OPS} operations"
        )));
    }
    let mut text = source.to_owned();
    let mut select = None;
    for (index, op) in ops.iter().enumerate() {
        let (changed, id) = apply_op(&text, op.clone()).map_err(|error| {
            SceneEditError::Batch(format!("operation {index} ({}): {error}", op_name(op)))
        })?;
        // Check each step, so an error names the operation that caused it.
        Scene::from_json(&changed).map_err(|error| {
            SceneEditError::Batch(format!("operation {index} ({}): {error}", op_name(op)))
        })?;
        text = changed;
        select = Some(id);
    }
    Ok((text, select))
}

fn op_name(op: &SceneOp) -> &'static str {
    match op {
        SceneOp::CreateObject { .. } => "create_object",
        SceneOp::DuplicateObject { .. } => "duplicate_object",
        SceneOp::SetObject { .. } => "set_object",
        SceneOp::DeleteObject { .. } => "delete_object",
        SceneOp::CreateGroup { .. } => "create_group",
        SceneOp::SetGroup { .. } => "set_group",
        SceneOp::Assign { .. } => "assign",
        SceneOp::Ungroup { .. } => "ungroup",
        SceneOp::DeleteGroup { .. } => "delete_group",
        SceneOp::DuplicateGroup { .. } => "duplicate_group",
        SceneOp::Move { .. } => "move",
        SceneOp::Rotate { .. } => "rotate",
    }
}

/// Compare the scenes on either side of a batch.
fn summarize(
    before: &str,
    after: String,
    select: Option<String>,
) -> Result<SceneOpsReceipt, SceneEditError> {
    let old = Scene::from_json(before)?;
    let new = Scene::from_json(&after)?;
    let ids = |scene: &Scene| -> BTreeSet<String> {
        scene
            .objects()
            .iter()
            .map(|object| object.id.clone())
            .chain(scene.groups().iter().map(|group| group.id.clone()))
            .collect()
    };
    let (old_ids, new_ids) = (ids(&old), ids(&new));
    let changed = old_ids
        .intersection(&new_ids)
        .filter(|id| match old.object(id) {
            Some(object) => new.object(id) != Some(object),
            None => new.group(id) != old.group(id),
        })
        .cloned()
        .collect();
    Ok(SceneOpsReceipt {
        before: before.to_owned(),
        created: new_ids.difference(&old_ids).cloned().collect(),
        deleted: old_ids.difference(&new_ids).cloned().collect(),
        changed,
        select: select.filter(|id| new_ids.contains(id)),
        after,
        warnings: Vec::new(),
    })
}

/// Check typed properties and scene exits on everything the batch touched.
fn validate(
    worktree: &Path,
    scene_path: &Path,
    receipt: &SceneOpsReceipt,
) -> Result<(), SceneEditError> {
    let scene = Scene::from_json(&receipt.after)?;
    let touched = || receipt.created.iter().chain(&receipt.changed);
    let has_properties = touched().any(|id| {
        scene
            .object(id)
            .is_some_and(|object| !object.properties.is_empty())
            || scene
                .group(id)
                .is_some_and(|group| !group.properties.is_empty())
    });
    if has_properties {
        let definitions = crate::project::ProjectManifest::discover(worktree)
            .map_err(|error| SceneEditError::Manifest(error.to_string()))?
            .map(|manifest| manifest.object_properties)
            .unwrap_or_default();
        for id in touched() {
            if let Some(object) = scene.object(id) {
                crate::object_properties::validate_object(&definitions, object)?;
            } else if let Some(group) = scene.group(id) {
                crate::object_properties::validate_values(
                    &definitions,
                    &group.id,
                    &group.properties,
                )?;
            }
        }
    }
    for object in touched().filter_map(|id| scene.object(id)) {
        if let Some(material) = &object.material {
            crate::materials::require(worktree, material)?;
        }
        if let Some(Behavior::EnterScene {
            scene: destination,
            arrival,
        }) = &object.behavior
        {
            let target = if destination == scene_path {
                Scene::from_json(&receipt.after)?
            } else {
                crate::scene_links::read_scene(worktree, destination)?.scene
            };
            crate::scene_links::arrival(&target, arrival)?;
        }
    }
    Ok(())
}

/// `steelgum.json` values that still name a deleted object or group.
fn manifest_references(worktree: &Path, deleted: &[String]) -> Vec<String> {
    if deleted.is_empty() {
        return Vec::new();
    }
    let text = match std::fs::read_to_string(worktree.join(crate::project::MANIFEST_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            return vec![format!(
                "Could not check steelgum.json for references: {error}"
            )];
        }
    };
    let manifest = match Node::parse(&text) {
        Ok(manifest) => manifest,
        Err(error) => {
            return vec![format!(
                "Could not check steelgum.json for references: {error}"
            )];
        }
    };
    let mut found = Vec::new();
    let mut pending = vec![(String::new(), &manifest)];
    while let Some((pointer, node)) = pending.pop() {
        match node {
            Node::String(text) if deleted.contains(text) => found.push(format!(
                "steelgum.json {pointer} still names deleted {text:?}"
            )),
            Node::Array(items) => pending.extend(
                items
                    .iter()
                    .enumerate()
                    .map(|(at, item)| (format!("{pointer}/{at}"), item)),
            ),
            Node::Object(entries) => pending.extend(entries.iter().map(|(key, value)| {
                (
                    format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1")),
                    value,
                )
            })),
            _ => {}
        }
    }
    found.sort();
    found
}

mod apply;
use apply::apply_op;

#[cfg(test)]
#[path = "scene_ops_tests.rs"]
mod tests;

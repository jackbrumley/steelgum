//! Batches of scene edits, applied all or nothing against one scene revision.
//!
//! Agents and the editor describe a change as a list of [`SceneOp`]s: create,
//! duplicate, change and delete objects, and build, move and rotate groups.
//! [`apply_scene_ops`] applies the whole list to the scene text the caller
//! read, validates the result and writes it once, rejecting the write if the
//! file changed. Unchanged objects keep their exact text.
//!
//! Operations apply in order to an in-memory copy, so a later operation sees
//! earlier ones. The checks split in two:
//!
//! - Each operation checks what concerns the operation itself: the objects
//!   and groups it names exist, a new ID is valid and free, a group would not
//!   hold itself, its offsets and names are usable, and the scene keeps sound
//!   IDs and group membership (`Scene::draft`). These errors name the
//!   operation's index.
//! - The scene rules, the project's rules (typed properties, materials,
//!   interaction actions, scene exits) and the search for references to
//!   deleted objects run once, on the result. A batch may pass through an
//!   invalid scene, such as a door given a mover before its trigger changes.
//!   Problems name a JSON Pointer into the result.
//!
//! The stale-revision check covers the whole batch: the file must still hold
//! the text the caller read when the one write happens.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Deserializer};

use crate::identity::Uuid;
use crate::object_properties::PropertyValue;
use crate::references::{Dangling, dangling_references};
use crate::scene_edit::{SceneEditError, edit_scene, refuse_trigger_targets};
use crate::{Behavior, Scene};
use steelgum_platform::error_chain::ErrorChain;

/// The most operations one batch may hold.
pub const MAX_SCENE_OPS: usize = 500;
const DEFAULT_COLOR: [u8; 3] = [131, 162, 202];

/// Typed property changes: a value sets a property and `None` removes it.
pub type PropertyChanges = BTreeMap<String, Option<PropertyValue>>;

/// One edit in a batch. IDs name objects or groups, which share one ID
/// space. A behavior names its target, and a scene exit its destination
/// and arrival, by label or UUID ([`BehaviorInput`]).
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum SceneOp {
    CreateObject {
        id: String,
        name: Option<String>,
        center: [f32; 3],
        size: [f32; 3],
        color: Option<[u8; 3]>,
        /// The collision layers it blocks. Defaults to every layer.
        blocks: Option<crate::CollisionLayers>,
        rotation: Option<[f32; 3]>,
        behavior: Option<BehaviorInput>,
        #[serde(default)]
        properties: BTreeMap<String, PropertyValue>,
        /// A surface material in `materials.json`, by label or UUID. The
        /// scene stores its UUID.
        material: Option<String>,
        mover: Option<crate::logic::Mover>,
        /// The input action by label or UUID; the scene stores its UUID.
        interactable: Option<crate::interaction::InteractableInput>,
        /// A point or spot light cast from the object's centre.
        light: Option<crate::scene_lights::Light>,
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
    /// Change an object's fields. `rotation`, `behavior`, `material`,
    /// `mover`, `interactable` or `light` set to null clears it.
    SetObject {
        id: String,
        name: Option<String>,
        center: Option<[f32; 3]>,
        size: Option<[f32; 3]>,
        color: Option<[u8; 3]>,
        /// The collision layers it blocks; replaces the whole list.
        blocks: Option<crate::CollisionLayers>,
        #[serde(default, deserialize_with = "present")]
        rotation: Option<Option<[f32; 3]>>,
        #[serde(default, deserialize_with = "present")]
        behavior: Option<Option<BehaviorInput>>,
        #[serde(default)]
        properties: PropertyChanges,
        #[serde(default, deserialize_with = "present")]
        material: Option<Option<String>>,
        #[serde(default, deserialize_with = "present")]
        mover: Option<Option<crate::logic::Mover>>,
        #[serde(default, deserialize_with = "present")]
        interactable: Option<Option<crate::interaction::InteractableInput>>,
        #[serde(default, deserialize_with = "present")]
        light: Option<Option<crate::scene_lights::Light>>,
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
    /// Replace the scene's environment: sun, ambient light, sky and fog.
    /// Null removes it, so the scene uses the project's lighting.
    SetEnvironment {
        environment: Option<crate::environment::Environment>,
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
    /// Every object and group the batch removed, including `emptied_groups`.
    pub deleted: Vec<String>,
    /// Groups removed because the batch left them with no members, rather
    /// than by a `delete_group` or `ungroup` that named them.
    pub emptied_groups: Vec<String>,
    /// The object or group the editor should select afterwards.
    pub select: Option<String>,
    /// What still names a deleted object or group, from the same search
    /// `steelgum_find_references` runs: references in this scene and in
    /// other documents, such as playtest routes and `steelgum.json`. A batch
    /// is written only when there are none.
    pub dangling: Dangling,
}

impl SceneOpsReceipt {
    /// What the batch did that the caller did not name, as sentences for
    /// a person or an agent, such as a group removed because it became empty.
    pub fn notes(&self) -> Vec<String> {
        self.emptied_groups
            .iter()
            .map(|group| format!("group {group:?} was removed because it became empty"))
            .collect()
    }
}

/// Apply a batch to the scene text the caller read and write it once.
/// A batch that would leave references to a deleted object or group is
/// refused; [`plan_scene_ops`] lists them.
pub fn apply_scene_ops(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    ops: &[SceneOp],
) -> Result<SceneOpsReceipt, SceneEditError> {
    edit_scene(worktree, scene_path, expected, |source| {
        let receipt = plan_scene_ops(worktree, scene_path, source, ops)?;
        refuse_dangling(&receipt)?;
        Ok((receipt.after.clone(), receipt))
    })
}

/// Refuse a delete that other places still name, from the deleter's side.
fn refuse_dangling(receipt: &SceneOpsReceipt) -> Result<(), SceneEditError> {
    let dangling = &receipt.dangling;
    if dangling.is_clear() {
        return Ok(());
    }
    let mut lines: Vec<String> = (dangling.references.iter())
        .map(|reference| {
            format!(
                "{} {} ({}) names {:?}",
                reference.file.display(),
                reference.pointer,
                reference.label,
                reference.id
            )
        })
        .collect();
    lines.extend(dangling.problems.iter().map(|problem| {
        format!(
            "{} could not be searched and may name it: {}",
            problem.file.display(),
            problem.message
        )
    }));
    Err(SceneEditError::DeleteLeavesReferences(format!(
        "deleting {} would leave references to missing objects, so nothing was written:\n{}\nRemove or change them first, for example with steelgum_edit_document, or delete the objects that hold them in the same batch. A dry run lists them under dangling",
        receipt.deleted.join(", "),
        lines.join("\n")
    )))
}

/// Run every check of [`apply_scene_ops`] on the scene text and return the
/// result without writing, for a dry run.
pub fn plan_scene_ops(
    worktree: &Path,
    scene_path: &Path,
    source: &str,
    ops: &[SceneOp],
) -> Result<SceneOpsReceipt, SceneEditError> {
    let applied = apply_ops(source, ops, &Lookups(Some(worktree)))?;
    let receipt = summarize(source, applied)?;
    validate(worktree, &receipt)?;
    if receipt.deleted.is_empty() {
        return Ok(receipt);
    }
    let before = Scene::draft(source)?;
    let deleted = (receipt.deleted.iter())
        .map(|label| match before.uuid_of(label) {
            Some(uuid) => Ok((label.clone(), uuid)),
            None => Err(SceneEditError::MissingObject(label.clone())),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let dangling =
        dangling_references(worktree, scene_path, &receipt.after, &deleted).map_err(|error| {
            SceneEditError::DeleteLeavesReferences(format!(
                "could not search the project for references to {}: {}",
                receipt.deleted.join(", "),
                ErrorChain(&error)
            ))
        })?;
    Ok(SceneOpsReceipt {
        dangling,
        ..receipt
    })
}

/// Apply a batch to scene text without touching the disk, for callers that
/// need only the text and the selection. The result may still break the
/// scene rules, which [`plan_scene_ops`] checks.
pub(crate) fn apply_text(
    source: &str,
    ops: &[SceneOp],
    lookups: &Lookups<'_>,
) -> Result<(String, Option<String>), SceneEditError> {
    let applied = apply_ops(source, ops, lookups)?;
    Ok((applied.text, applied.select))
}

/// A batch applied to scene text.
struct Applied {
    text: String,
    select: Option<String>,
    /// Groups an operation removed without naming them, in the order removed.
    emptied_groups: Vec<String>,
}

fn apply_ops(
    source: &str,
    ops: &[SceneOp],
    lookups: &Lookups<'_>,
) -> Result<Applied, SceneEditError> {
    if ops.is_empty() || ops.len() > MAX_SCENE_OPS {
        return Err(SceneEditError::Batch(format!(
            "send 1 to {MAX_SCENE_OPS} operations"
        )));
    }
    let mut text = source.to_owned();
    let mut select = None;
    let mut emptied_groups = Vec::new();
    let mut before = Scene::draft(source)?;
    let original: Vec<(Uuid, String)> = (before.labels().into_iter())
        .map(|(uuid, label)| (uuid, label.to_owned()))
        .collect();
    for (index, op) in ops.iter().enumerate() {
        let failed = |error: SceneEditError| {
            SceneEditError::Batch(format!(
                "operation {index} ({}): {}",
                op_name(op),
                ErrorChain(&error)
            ))
        };
        let (changed, id) = apply_op(&text, op.clone(), lookups).map_err(failed)?;
        // Check IDs and groups after each step, so a collision names the
        // operation that caused it. The scene rules wait for the result.
        let after = Scene::draft(&changed)
            .map_err(SceneEditError::from)
            .map_err(failed)?;
        crate::scene_identity::check_labels_kept(&original, &after).map_err(failed)?;
        emptied_groups.extend(emptied_by(op, &before, &after));
        before = after;
        text = changed;
        select = Some(id);
    }
    Ok(Applied {
        text,
        select,
        emptied_groups,
    })
}

/// The groups an operation removed without naming them: a group whose
/// last member it deleted or moved out, and in turn a parent group left
/// with none. A `delete_group` names its group and the groups inside it,
/// and an `ungroup` names its group.
fn emptied_by(op: &SceneOp, before: &Scene, after: &Scene) -> Vec<String> {
    let named = |group: &str| match op {
        SceneOp::DeleteGroup { group: deleted } => before.is_within(group, deleted),
        SceneOp::Ungroup { group: ungrouped } => group == ungrouped,
        _ => false,
    };
    before
        .groups()
        .iter()
        .map(|group| group.id.as_str())
        .filter(|group| after.group(group).is_none() && !named(group))
        .map(str::to_owned)
        .collect()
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
        SceneOp::SetEnvironment { .. } => "set_environment",
    }
}

/// Compare the scenes on either side of a batch.
fn summarize(before: &str, applied: Applied) -> Result<SceneOpsReceipt, SceneEditError> {
    let Applied {
        text: after,
        select,
        emptied_groups,
    } = applied;
    let old = Scene::draft(before)?;
    let new = Scene::draft(&after)?;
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
    let deleted: Vec<String> = old_ids.difference(&new_ids).cloned().collect();
    Ok(SceneOpsReceipt {
        before: before.to_owned(),
        created: new_ids.difference(&old_ids).cloned().collect(),
        emptied_groups,
        deleted,
        changed,
        select: select.filter(|id| new_ids.contains(id)),
        after,
        dangling: Dangling::default(),
    })
}

/// Check the batch's result: triggers left without their target, the scene
/// rules, then typed properties, materials, actions and scene exits on
/// everything the batch touched.
fn validate(worktree: &Path, receipt: &SceneOpsReceipt) -> Result<(), SceneEditError> {
    let draft = Scene::draft(&receipt.after)?;
    let before = Scene::draft(&receipt.before)?;
    let deleted = (receipt.deleted.iter())
        .filter_map(|label| before.uuid_of(label))
        .collect();
    refuse_trigger_targets(&before, &draft, &deleted)?;
    let scene = final_scene(&receipt.after, &draft)?;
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
        let definitions = crate::scene_edit::property_definitions(worktree)?;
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
    crate::interaction::check_project_actions(worktree, &scene, |id| {
        touched().any(|touched| touched == id)
    })?;
    for object in touched().filter_map(|id| scene.object(id)) {
        if let Some(material) = object.material {
            crate::materials::resolve(worktree, &material.to_string())?;
        }
        if let Some(Behavior::EnterScene {
            scene: destination,
            arrival,
        }) = object.behavior
        {
            crate::scene_links::check_exit(worktree, &scene, destination, arrival)?;
        }
    }
    Ok(())
}

/// Validate the scene a batch would write. An error about one object or
/// group names its JSON Pointer in the result; rule problems inside objects
/// carry their own.
fn final_scene(after: &str, draft: &Scene) -> Result<Scene, SceneEditError> {
    Scene::from_json(after).map_err(|error| {
        let at = match error.subject().and_then(|id| pointer(draft, id)) {
            Some(pointer) => format!(" at {pointer}"),
            None => String::new(),
        };
        SceneEditError::Batch(format!(
            "the scene after the batch is invalid{at}, so nothing was written: {}",
            ErrorChain(&error)
        ))
    })
}

/// The JSON Pointer of an object or group in the scene file.
fn pointer(scene: &Scene, id: &str) -> Option<String> {
    if let Some(index) = scene.objects().iter().position(|object| object.id == id) {
        return Some(format!("/objects/{index}"));
    }
    let index = scene.groups().iter().position(|group| group.id == id)?;
    Some(format!("/groups/{index}"))
}

mod apply;
mod input;
use apply::apply_op;
pub use input::BehaviorInput;
pub(crate) use input::Lookups;

#[cfg(test)]
#[path = "scene_ops_generator_tests.rs"]
mod generator_tests;
#[cfg(test)]
#[path = "scene_ops_property_tests.rs"]
mod property_tests;
#[cfg(test)]
#[path = "scene_ops_tests.rs"]
mod tests;

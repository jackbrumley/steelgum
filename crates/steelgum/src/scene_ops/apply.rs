//! How each scene operation changes the scene text.
//!
//! An operation checks what concerns itself: that the objects and groups it
//! names exist, that a new ID is free and valid, that a group would not hold
//! itself, and that its own numbers and names are usable. It reads the scene
//! as a draft, so the scene rules are checked once, on the batch's result.

use std::collections::{BTreeMap, BTreeSet};

use super::Lookups;
use super::{DEFAULT_COLOR, PropertyChanges, SceneOp};
use crate::identity::Uuid;
use crate::json_text::{Node, Numbers, rewrite};
use crate::object_properties::PropertyValue;
use crate::scene_edit::{SceneEdit, SceneEditError, edit_text, unique_id};
use crate::scene_groups::GroupEdit;
use crate::scene_rotation::{wrap_degrees, yaw_about};
use crate::{Scene, SceneDocument, SceneError, SceneObject, identity, valid_name};

pub(super) fn apply_op(
    source: &str,
    op: SceneOp,
    lookups: &Lookups<'_>,
) -> Result<(String, String), SceneEditError> {
    match op {
        SceneOp::CreateObject {
            id,
            name,
            center,
            size,
            color,
            blocks,
            rotation,
            behavior,
            properties,
            material,
            mover,
            interactable,
            light,
            group,
        } => {
            let material = material
                .map(|material| lookups.material(&material))
                .transpose()?;
            let interactable = interactable
                .map(|interactable| lookups.interactable(interactable))
                .transpose()?;
            typed(source, |document| {
                fresh_id(document, &id)?;
                check_name(&id, name.as_deref())?;
                let uuid = Uuid::mint();
                // A trigger may name itself or objects created before it.
                let behavior = behavior
                    .map(|behavior| lookups.behavior(behavior, document))
                    .transpose()?;
                document.objects.push(SceneObject {
                    id: id.clone(),
                    uuid,
                    name,
                    center,
                    size,
                    color: color.unwrap_or(DEFAULT_COLOR),
                    blocks: blocks.unwrap_or(crate::CollisionLayers::ALL),
                    rotation,
                    behavior,
                    properties,
                    material,
                    mover,
                    interactable,
                    light,
                });
                if let Some(group) = group {
                    group_mut(document, &group)?.members.push(uuid);
                }
                Ok(id)
            })
        }
        SceneOp::DuplicateObject {
            id,
            new_id,
            name,
            offset,
        } => {
            let scene = Scene::draft(source)?;
            let mut copy = scene
                .object(&id)
                .cloned()
                .ok_or_else(|| SceneEditError::MissingObject(id.clone()))?;
            copy.id = match new_id {
                Some(new_id) => new_id,
                None => unique_id(&scene, &format!("{id}-copy"))?,
            };
            // A copy is a new record with its own identity.
            let source_uuid = copy.uuid;
            copy.uuid = Uuid::mint();
            // Without an offset the copy sits beside the original, as in the editor.
            let offset = offset.unwrap_or([copy.size[0] + 0.25, 0., 0.]);
            add(&mut copy.center, offset);
            if name.is_some() {
                check_name(&copy.id, name.as_deref())?;
                copy.name = name;
            }
            typed(source, |document| {
                fresh_id(document, &copy.id)?;
                let copy_id = copy.id.clone();
                let copy_uuid = copy.uuid;
                document.objects.push(copy);
                crate::scene_groups::add_beside(&mut document.groups, source_uuid, copy_uuid);
                Ok(copy_id)
            })
        }
        SceneOp::SetObject {
            id,
            name,
            center,
            size,
            color,
            blocks,
            rotation,
            behavior,
            properties,
            material,
            mover,
            interactable,
            light,
        } => {
            let material = match material {
                Some(Some(material)) => Some(Some(lookups.material(&material)?)),
                Some(None) => Some(None),
                None => None,
            };
            let interactable = match interactable {
                Some(Some(interactable)) => Some(Some(lookups.interactable(interactable)?)),
                Some(None) => Some(None),
                None => None,
            };
            typed(source, |document| {
                check_name(&id, name.as_deref())?;
                let behavior = match behavior {
                    Some(Some(behavior)) => Some(Some(lookups.behavior(behavior, document)?)),
                    Some(None) => Some(None),
                    None => None,
                };
                let object = object_mut(document, &id)?;
                object.name = name.or(object.name.take());
                object.center = center.unwrap_or(object.center);
                object.size = size.unwrap_or(object.size);
                object.color = color.unwrap_or(object.color);
                object.blocks = blocks.unwrap_or(object.blocks);
                if let Some(rotation) = rotation {
                    object.rotation = rotation;
                }
                if let Some(behavior) = behavior {
                    object.behavior = behavior;
                }
                if let Some(material) = material {
                    object.material = material;
                }
                if let Some(mover) = mover {
                    object.mover = mover;
                }
                if let Some(interactable) = interactable {
                    object.interactable = interactable;
                }
                if let Some(light) = light {
                    object.light = light;
                }
                apply_properties(&mut object.properties, properties);
                Ok(id)
            })
        }
        SceneOp::DeleteObject { id } => edit_text(source, SceneEdit::Delete { id }),
        SceneOp::CreateGroup {
            id,
            name,
            members,
            parent,
            properties,
        } => {
            let (text, created) =
                edit_text(source, SceneEdit::Group(GroupEdit::Create { members }))?;
            let (text, created) = match parent {
                Some(parent) => {
                    let (text, _) = edit_text(
                        &text,
                        SceneEdit::Group(GroupEdit::Assign {
                            members: vec![created.clone()],
                            group: Some(parent),
                        }),
                    )?;
                    (text, created)
                }
                None => (text, created),
            };
            typed(&text, |document| {
                let id = match id {
                    Some(id) => rename_id(document, &created, id)?,
                    None => created,
                };
                if let Some(name) = name {
                    check_name(&id, Some(&name))?;
                    group_mut(document, &id)?.name = name;
                }
                group_mut(document, &id)?.properties = properties;
                Ok(id)
            })
        }
        SceneOp::SetGroup {
            id,
            name,
            properties,
        } => typed(source, |document| {
            check_name(&id, name.as_deref())?;
            let group = group_mut(document, &id)?;
            if let Some(name) = name {
                group.name = name;
            }
            apply_properties(&mut group.properties, properties);
            Ok(id)
        }),
        SceneOp::Assign { members, group } => edit_text(
            source,
            SceneEdit::Group(GroupEdit::Assign { members, group }),
        ),
        SceneOp::Ungroup { group } => {
            edit_text(source, SceneEdit::Group(GroupEdit::Ungroup { group }))
        }
        SceneOp::DeleteGroup { group } => {
            let scene = Scene::draft(source)?;
            if scene.group(&group).is_none() {
                return Err(SceneEditError::MissingGroup(group));
            }
            let doomed: BTreeSet<Uuid> = scene
                .group_objects(&group)
                .into_iter()
                .map(|object| object.uuid)
                .collect();
            let group_uuid = scene
                .uuid_of(&group)
                .ok_or_else(|| SceneEditError::MissingGroup(group.clone()))?;
            typed(source, |document| {
                document
                    .objects
                    .retain(|object| !doomed.contains(&object.uuid));
                let mut groups = std::mem::take(&mut document.groups);
                for uuid in doomed.iter().chain([&group_uuid]) {
                    crate::scene_groups::remove_member(&mut groups, *uuid);
                    crate::scene_structures::forget_object(&mut groups, *uuid);
                }
                groups.retain(|candidate| !scene.is_within(&candidate.id, &group));
                document.groups = groups;
                Ok(group.clone())
            })
        }
        SceneOp::DuplicateGroup {
            group,
            offset,
            name,
        } => {
            let scene = Scene::draft(source)?;
            let (_, size) = scene
                .group_bounds(&group)
                .ok_or_else(|| SceneEditError::MissingGroup(group.clone()))?;
            let (text, copy) = edit_text(source, SceneEdit::Group(GroupEdit::Duplicate { group }))?;
            let text = match offset {
                Some(mut offset) => {
                    offset[0] -= size[0] + 0.25;
                    apply_op(
                        &text,
                        SceneOp::Move {
                            ids: vec![copy.clone()],
                            offset,
                        },
                        lookups,
                    )?
                    .0
                }
                None => text,
            };
            match name {
                Some(name) => apply_op(
                    &text,
                    SceneOp::SetGroup {
                        id: copy,
                        name: Some(name),
                        properties: BTreeMap::new(),
                    },
                    lookups,
                ),
                None => Ok((text, copy)),
            }
        }
        SceneOp::Move { ids, offset } => {
            if !offset.iter().all(|value| value.is_finite()) {
                return Err(SceneEditError::Batch("the offset must be finite".into()));
            }
            let moved = objects_of(source, &ids)?;
            typed(source, |document| {
                for object in document
                    .objects
                    .iter_mut()
                    .filter(|object| moved.contains(&object.id))
                {
                    add(&mut object.center, offset);
                }
                Ok(ids[0].clone())
            })
        }
        SceneOp::Rotate {
            ids,
            yaw_degrees,
            pivot,
        } => {
            if !yaw_degrees.is_finite()
                || pivot.is_some_and(|pivot| !pivot.iter().all(|v| v.is_finite()))
            {
                return Err(SceneEditError::Batch(
                    "the yaw and pivot must be finite".into(),
                ));
            }
            let turned = objects_of(source, &ids)?;
            let scene = Scene::draft(source)?;
            let pivot = pivot.unwrap_or_else(|| {
                let (low, high) = scene
                    .objects()
                    .iter()
                    .filter(|object| turned.contains(&object.id))
                    .fold(
                        ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
                        |(low, high), object| {
                            let extent = object.world_extent();
                            let half = [extent[0] / 2., extent[2] / 2.];
                            let at = [object.center[0], object.center[2]];
                            (
                                [low[0].min(at[0] - half[0]), low[1].min(at[1] - half[1])],
                                [high[0].max(at[0] + half[0]), high[1].max(at[1] + half[1])],
                            )
                        },
                    );
                [(low[0] + high[0]) / 2., (low[1] + high[1]) / 2.]
            });
            typed(source, |document| {
                for object in document
                    .objects
                    .iter_mut()
                    .filter(|object| turned.contains(&object.id))
                {
                    object.center = yaw_about(object.center, pivot, yaw_degrees).map(tidy);
                    // No rotation is the unrotated pose, all three angles zero.
                    let [pitch, yaw, roll] = object.rotation.unwrap_or([0.; 3]);
                    object.rotation = Some([pitch, wrap_degrees(yaw + yaw_degrees), roll]);
                }
                Ok(ids[0].clone())
            })
        }
        SceneOp::SetEnvironment { environment } => {
            if let Some(environment) = &environment {
                environment.validate().map_err(SceneEditError::Batch)?;
            }
            typed(source, |document| {
                document.environment = environment;
                Ok(ENVIRONMENT_SELECTION.to_owned())
            })
        }
    }
}

/// What a batch that only sets the environment reports as its selection.
/// It names no object, so the receipt drops it.
const ENVIRONMENT_SELECTION: &str = "environment";

/// Edit the typed scene and write back only what changed.
fn typed(
    source: &str,
    edit: impl FnOnce(&mut SceneDocument) -> Result<String, SceneEditError>,
) -> Result<(String, String), SceneEditError> {
    let scene = Scene::draft(source)?;
    let mut document = scene.document;
    let id = edit(&mut document)?;
    // A value the scene cannot store, such as a number beyond f32's range
    // that read as infinity, is refused here, naming the operation.
    let node = Node::from_serialize(&document).map_err(|error| {
        SceneEditError::Batch(format!(
            "the result cannot be written: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })?;
    let text = rewrite(source, &node, Numbers::F32).map_err(SceneError::from)?;
    Ok((text, id))
}

fn add(center: &mut [f32; 3], offset: [f32; 3]) {
    for (value, offset) in center.iter_mut().zip(offset) {
        *value = tidy(*value + offset);
    }
}

/// Round a computed coordinate to 0.01 mm, so `-48.975 + 1.95` is written
/// as `-47.025` rather than the nearest `f32`, `-47.024998`.
fn tidy(value: f32) -> f32 {
    ((f64::from(value) * 1e5).round() / 1e5) as f32
}

fn apply_properties(target: &mut BTreeMap<String, PropertyValue>, changes: PropertyChanges) {
    for (key, value) in changes {
        match value {
            Some(value) => target.insert(key, value),
            None => target.remove(&key),
        };
    }
}

fn check_name(id: &str, name: Option<&str>) -> Result<(), SceneEditError> {
    match name {
        Some(name) if !valid_name(name) => Err(SceneError::InvalidName(id.to_owned()).into()),
        _ => Ok(()),
    }
}

fn fresh_id(document: &SceneDocument, id: &str) -> Result<(), SceneEditError> {
    if !identity::valid_label(id) {
        return Err(SceneError::InvalidId(id.to_owned()).into());
    }
    let taken = document.objects.iter().any(|object| object.id == id)
        || document.groups.iter().any(|group| group.id == id);
    if taken {
        return Err(SceneError::DuplicateId(id.to_owned()).into());
    }
    Ok(())
}

fn object_mut<'a>(
    document: &'a mut SceneDocument,
    id: &str,
) -> Result<&'a mut SceneObject, SceneEditError> {
    document
        .objects
        .iter_mut()
        .find(|object| object.id == id)
        .ok_or_else(|| SceneEditError::MissingObject(id.to_owned()))
}

fn group_mut<'a>(
    document: &'a mut SceneDocument,
    id: &str,
) -> Result<&'a mut crate::SceneGroup, SceneEditError> {
    document
        .groups
        .iter_mut()
        .find(|group| group.id == id)
        .ok_or_else(|| SceneEditError::MissingGroup(id.to_owned()))
}

/// Give a just-created object or group the caller's label. References
/// store its UUID, so they need no change.
fn rename_id(
    document: &mut SceneDocument,
    from: &str,
    to: String,
) -> Result<String, SceneEditError> {
    fresh_id(document, &to)?;
    for object in &mut document.objects {
        if object.id == from {
            object.id.clone_from(&to);
        }
    }
    for group in &mut document.groups {
        if group.id == from {
            group.id.clone_from(&to);
        }
    }
    Ok(to)
}

/// Every object the IDs name, directly or inside a named group.
fn objects_of(source: &str, ids: &[String]) -> Result<BTreeSet<String>, SceneEditError> {
    if ids.is_empty() {
        return Err(SceneEditError::NoObjects);
    }
    let scene = Scene::draft(source)?;
    let mut objects = BTreeSet::new();
    for id in ids {
        if scene.object(id).is_none() && scene.group(id).is_none() {
            return Err(SceneEditError::MissingObject(id.clone()));
        }
        objects.extend(
            scene
                .group_objects(id)
                .into_iter()
                .map(|object| object.id.clone()),
        );
    }
    Ok(objects)
}

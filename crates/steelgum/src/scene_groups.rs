//! Object groups: validation, bounds and edits that keep other scene text intact.
//!
//! A group lists objects and other groups. Every object or group has at most
//! one parent group, and no group contains itself.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::identity::Uuid;
use crate::scene_edit::{SceneEditError, unique_id};
use crate::{Scene, SceneError, SceneGroup, SceneObject, identity, valid_name};

/// An edit to the groups in one scene. Members are object or group IDs.
#[derive(Clone, Debug, PartialEq)]
pub enum GroupEdit {
    /// Start a new group from objects and groups, taking them out of their
    /// parents. If they all shared a parent, the new group joins that parent.
    Create { members: Vec<String> },
    /// Move objects or groups into a group, or out of their groups with `None`.
    Assign {
        members: Vec<String>,
        group: Option<String>,
    },
    /// Move every object in the group, including nested groups, by one offset.
    Move { group: String, offset: [f32; 3] },
    /// Copy the group, its nested groups and their objects beside the original.
    Duplicate { group: String },
    /// Remove the group. Its members join its parent group, if any.
    Ungroup { group: String },
}

/// Check labels, membership and nesting. Members are UUIDs of the scene's
/// objects and groups.
pub(crate) fn validate(groups: &[SceneGroup], objects: &[SceneObject]) -> Result<(), SceneError> {
    let invalid = |id: &str| Err(SceneError::InvalidGroup(id.to_owned()));
    let labels: HashSet<&str> = objects.iter().map(|object| object.id.as_str()).collect();
    let mut known: HashSet<Uuid> = objects.iter().map(|object| object.uuid).collect();
    let mut ids = HashSet::new();
    for group in groups {
        if !identity::valid_label(&group.id)
            || labels.contains(group.id.as_str())
            || !ids.insert(group.id.as_str())
            || !valid_name(&group.name)
            || group.members.is_empty()
        {
            return invalid(&group.id);
        }
        known.insert(group.uuid);
    }
    let mut parents: HashMap<Uuid, Uuid> = HashMap::new();
    for group in groups {
        for member in &group.members {
            if !known.contains(member) {
                return Err(SceneError::Dangling {
                    holder: group.id.clone(),
                    role: "group member",
                    uuid: *member,
                });
            }
            if parents.insert(*member, group.uuid).is_some() {
                return invalid(&group.id);
            }
        }
    }
    // Following parents from any group must end before returning to it.
    for group in groups {
        let mut current = group.uuid;
        for _ in 0..groups.len() {
            match parents.get(&current) {
                Some(&parent) if parent == group.uuid => return invalid(&group.id),
                Some(&parent) => current = parent,
                None => break,
            }
        }
    }
    Ok(())
}

impl Scene {
    /// Every object inside a group, including objects in nested groups.
    pub fn group_objects(&self, id: &str) -> Vec<&SceneObject> {
        self.uuid_of(id)
            .map_or_else(Vec::new, |uuid| self.group_objects_by_uuid(uuid))
    }

    /// [`Scene::group_objects`] by UUID.
    pub fn group_objects_by_uuid(&self, uuid: Uuid) -> Vec<&SceneObject> {
        let mut objects = Vec::new();
        let mut pending = vec![uuid];
        while let Some(current) = pending.pop() {
            if let Some(object) = self.object_by_uuid(current) {
                objects.push(object);
            } else if let Some(group) = self.group_by_uuid(current) {
                pending.extend(group.members.iter().rev());
            }
        }
        objects
    }

    /// The labels of a group's direct members, in order.
    pub fn member_labels(&self, group: &str) -> Vec<&str> {
        self.group(group).map_or_else(Vec::new, |group| {
            (group.members.iter())
                .filter_map(|member| self.label_of(*member))
                .collect()
        })
    }

    /// True when `id` is `group` or sits anywhere inside it.
    pub fn is_within(&self, id: &str, group: &str) -> bool {
        let mut current = Some(id);
        while let Some(item) = current {
            if item == group {
                return true;
            }
            current = self.group_of(item).map(|parent| parent.id.as_str());
        }
        false
    }

    /// The box that encloses every object in a group, as a center and size.
    pub fn group_bounds(&self, id: &str) -> Option<([f32; 3], [f32; 3])> {
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for object in self.group_objects(id) {
            let extent = object.world_extent();
            for axis in 0..3 {
                low[axis] = low[axis].min(object.center[axis] - extent[axis] / 2.);
                high[axis] = high[axis].max(object.center[axis] + extent[axis] / 2.);
            }
        }
        low[0].is_finite().then(|| {
            (
                std::array::from_fn(|axis| (low[axis] + high[axis]) / 2.),
                std::array::from_fn(|axis| high[axis] - low[axis]),
            )
        })
    }
}

/// Apply a group edit and return the changed text with the ID to select next.
pub(crate) fn edit(
    source: &str,
    scene: &Scene,
    command: GroupEdit,
) -> Result<(String, String), SceneEditError> {
    let missing_group = |id: &str| SceneEditError::MissingGroup(id.to_owned());
    let mut groups = scene.groups().to_vec();
    match command {
        GroupEdit::Create { members } => {
            let members = existing(scene, members)?;
            let first = name_of(scene, &members[0]);
            let name = format!("{first} group");
            let parents: HashSet<_> = members
                .iter()
                .map(|member| scene.group_of(member).map(|parent| parent.id.clone()))
                .collect();
            let shared_parent = (parents.len() == 1)
                .then(|| parents.into_iter().next().flatten())
                .flatten();
            let uuids = uuids(scene, &members);
            let group = SceneGroup {
                id: unique_id(scene, "group")?,
                uuid: Uuid::mint(),
                name: if valid_name(&name) {
                    name
                } else {
                    "Group".into()
                },
                members: uuids.clone(),
                properties: Default::default(),
                structure: None,
            };
            let id = group.id.clone();
            // Hold the shared parent's place before its members leave it.
            if let Some(parent) = &shared_parent
                && let Some(parent) = groups.iter_mut().find(|candidate| &candidate.id == parent)
            {
                parent.members.push(group.uuid);
            }
            for member in &uuids {
                remove_member(&mut groups, *member);
            }
            groups.push(group);
            Ok((write_groups(source, &groups)?, id))
        }
        GroupEdit::Assign { members, group } => {
            let members = existing(scene, members)?;
            if let Some(group) = &group {
                if scene.group(group).is_none() {
                    return Err(missing_group(group));
                }
                if members.iter().any(|member| scene.is_within(group, member)) {
                    return Err(SceneEditError::GroupCycle(group.clone()));
                }
            }
            let selected = group.clone().unwrap_or_else(|| members[0].clone());
            // Members already in the target stay put, so the target never empties.
            let moving: Vec<String> = members
                .into_iter()
                .filter(|member| {
                    scene.group_of(member).map(|current| &current.id) != group.as_ref()
                })
                .collect();
            if moving.is_empty() {
                return Ok((source.to_owned(), selected));
            }
            let moving = uuids(scene, &moving);
            for member in &moving {
                remove_member(&mut groups, *member);
            }
            if let Some(group) = &group {
                groups
                    .iter_mut()
                    .find(|candidate| &candidate.id == group)
                    .ok_or_else(|| missing_group(group))?
                    .members
                    .extend(moving);
            }
            Ok((write_groups(source, &groups)?, selected))
        }
        GroupEdit::Move { group, offset } => {
            if !offset.iter().all(|value| value.is_finite()) {
                return Err(SceneError::InvalidBounds(group).into());
            }
            if scene.group(&group).is_none() {
                return Err(missing_group(&group));
            }
            let moved: Vec<SceneObject> = scene
                .group_objects(&group)
                .into_iter()
                .map(|object| {
                    let mut object = object.clone();
                    for (center, offset) in object.center.iter_mut().zip(offset) {
                        *center += offset;
                    }
                    object
                })
                .collect();
            Ok((replace_objects(source, scene, &moved)?, group))
        }
        GroupEdit::Duplicate { group } => {
            let (_, size) = scene
                .group_bounds(&group)
                .ok_or_else(|| missing_group(&group))?;
            duplicate(source, scene, &group, size[0] + 0.25)
        }
        GroupEdit::Ungroup { group } => {
            let index = groups
                .iter()
                .position(|candidate| candidate.id == group)
                .ok_or_else(|| missing_group(&group))?;
            let removed = groups.remove(index);
            let parent = groups.iter_mut().find_map(|candidate| {
                let at = candidate
                    .members
                    .iter()
                    .position(|member| *member == removed.uuid)?;
                Some((candidate, at))
            });
            if let Some((parent, at)) = parent {
                parent.members.splice(at..=at, removed.members);
            }
            Ok((write_groups(source, &groups)?, group))
        }
    }
}

fn name_of<'a>(scene: &'a Scene, id: &'a str) -> &'a str {
    scene
        .object(id)
        .map(SceneObject::display_name)
        .or_else(|| scene.group(id).map(|group| group.name.as_str()))
        .unwrap_or(id)
}

/// The UUIDs of objects and groups [`existing`] checked.
fn uuids(scene: &Scene, members: &[String]) -> Vec<Uuid> {
    members
        .iter()
        .filter_map(|member| scene.uuid_of(member))
        .collect()
}

/// The requested objects and groups without repeats, each checked to exist.
fn existing(scene: &Scene, members: Vec<String>) -> Result<Vec<String>, SceneEditError> {
    let mut seen = HashSet::new();
    let members: Vec<String> = members
        .into_iter()
        .filter(|member| seen.insert(member.clone()))
        .collect();
    if members.is_empty() {
        return Err(SceneEditError::NoObjects);
    }
    if let Some(missing) = members
        .iter()
        .find(|member| scene.object(member).is_none() && scene.group(member).is_none())
    {
        return Err(SceneEditError::MissingObject(missing.clone()));
    }
    Ok(members)
}

/// Copy a group and everything inside it beside the original. Every copy
/// gets a new UUID, and references inside the copied set (members, trigger
/// targets, structure pieces) follow the copies; references to records
/// outside it keep theirs.
fn duplicate(
    source: &str,
    scene: &Scene,
    group: &str,
    shift: f32,
) -> Result<(String, String), SceneEditError> {
    let mut taken: HashSet<String> = HashSet::new();
    let mut fresh = |prefix: String| -> Result<String, SceneEditError> {
        let id = crate::scene_edit::free_id(&prefix, |id| {
            scene.object(id).is_none() && scene.group(id).is_none() && !taken.contains(id)
        })?;
        taken.insert(id.clone());
        Ok(id)
    };
    let root = scene
        .group(group)
        .ok_or_else(|| SceneEditError::MissingGroup(group.to_owned()))?;
    let mut nested = Vec::new();
    let mut pending = vec![root];
    while let Some(current) = pending.pop() {
        pending.extend((current.members.iter()).filter_map(|member| scene.group_by_uuid(*member)));
        nested.push(current);
    }
    let objects = scene.group_objects(group);
    let mut copies: HashMap<Uuid, (String, Uuid)> = HashMap::new();
    for object in &objects {
        let label = fresh(format!("{}-copy", object.id))?;
        copies.insert(object.uuid, (label, Uuid::mint()));
    }
    for original in &nested {
        copies.insert(original.uuid, (fresh("group".into())?, Uuid::mint()));
    }
    let remap = |uuid: Uuid| copies.get(&uuid).map(|(_, copy)| *copy);
    let mut changed = source.to_owned();
    for object in objects {
        let mut copy = object.clone();
        (copy.id, copy.uuid) = copies[&object.uuid].clone();
        copy.center[0] += shift;
        if let Some(target) = copy.behavior.as_mut().and_then(crate::Behavior::target_mut)
            && let Some(copied) = remap(*target)
        {
            *target = copied;
        }
        changed = crate::scene_edit::splice::append_object(&changed, &copy)?;
    }
    let mut groups = scene.groups().to_vec();
    for original in nested {
        let (id, uuid) = copies[&original.uuid].clone();
        groups.push(SceneGroup {
            id,
            uuid,
            name: if original.uuid == root.uuid {
                copy_name(&original.name)
            } else {
                original.name.clone()
            },
            members: original
                .members
                .iter()
                .map(|member| remap(*member).unwrap_or(*member))
                .collect(),
            properties: original.properties.clone(),
            structure: match &original.structure {
                Some(structure) => Some(
                    crate::scene_structures::rename_pieces(structure, remap).ok_or_else(|| {
                        crate::SceneError::InvalidStructure {
                            group: original.id.clone(),
                            reason: "a piece with its own density was not copied".into(),
                        }
                    })?,
                ),
                None => None,
            },
        });
    }
    let (id, uuid) = copies[&root.uuid].clone();
    add_beside(&mut groups, root.uuid, uuid);
    Ok((write_groups(&changed, &groups)?, id))
}

fn copy_name(name: &str) -> String {
    let name = format!("{name} copy");
    if valid_name(&name) {
        name
    } else {
        "Group copy".into()
    }
}

/// Take an item out of its group. A group left empty is removed from its own
/// parent in turn.
pub(crate) fn remove_member(groups: &mut Vec<SceneGroup>, item: Uuid) {
    let mut removing = vec![item];
    while let Some(item) = removing.pop() {
        for group in groups.iter_mut() {
            group.members.retain(|member| *member != item);
        }
        let (empty, kept): (Vec<_>, Vec<_>) = std::mem::take(groups)
            .into_iter()
            .partition(|group| group.members.is_empty());
        *groups = kept;
        removing.extend(empty.into_iter().map(|group| group.uuid));
    }
}

/// Put a copied object or group in the same group as its source.
pub(crate) fn add_beside(groups: &mut [SceneGroup], source: Uuid, copy: Uuid) -> bool {
    let Some(group) = groups
        .iter_mut()
        .find(|group| group.members.contains(&source))
    else {
        return false;
    };
    group.members.push(copy);
    true
}

pub(crate) fn rename(
    source: &str,
    scene: &Scene,
    id: &str,
    name: &str,
) -> Result<String, SceneEditError> {
    let mut groups = scene.groups().to_vec();
    let group = groups
        .iter_mut()
        .find(|group| group.id == id)
        .ok_or_else(|| SceneEditError::MissingGroup(id.to_owned()))?;
    if group.name == name {
        return Ok(source.to_owned());
    }
    name.clone_into(&mut group.name);
    write_groups(source, &groups)
}

#[derive(Deserialize)]
struct Layout<'a> {
    #[serde(borrow, default)]
    groups: Option<&'a RawValue>,
    #[serde(borrow)]
    objects: &'a RawValue,
}

#[derive(Deserialize)]
struct ObjectEntries<'a> {
    #[serde(borrow)]
    objects: Vec<&'a RawValue>,
}

fn offset(source: &str, value: &RawValue) -> std::ops::Range<usize> {
    let start = value.get().as_ptr().addr() - source.as_ptr().addr();
    start..start + value.get().len()
}

/// Replace the scene's group list, adding it before `objects` when absent.
///
/// The list is rewritten one group per line. Objects keep their exact text.
pub(crate) fn write_groups(source: &str, groups: &[SceneGroup]) -> Result<String, SceneEditError> {
    let layout: Layout<'_> = serde_json::from_str(source).map_err(SceneError::from)?;
    let objects = offset(source, layout.objects);
    let key = source[..objects.start]
        .rfind("\"objects\"")
        .ok_or_else(|| SceneError::Json(serde::de::Error::custom("missing \"objects\" key")))?;
    let line_start = source[..key].rfind('\n').map_or(0, |index| index + 1);
    let indent = &source[line_start..key];
    let indent = if indent.trim().is_empty() { indent } else { "" };
    let entries = groups
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()
        .map_err(SceneError::from)?;
    let list = if entries.is_empty() {
        "[]".to_owned()
    } else {
        format!(
            "[\n{indent}  {}\n{indent}]",
            entries.join(&format!(",\n{indent}  "))
        )
    };
    let edits = vec![match layout.groups {
        Some(existing) => (offset(source, existing), list),
        None => {
            let separator = if indent.is_empty() { " " } else { "\n" };
            (key..key, format!("\"groups\": {list},{separator}{indent}"))
        }
    }];
    Ok(apply(source, edits))
}

/// Apply non-overlapping replacements from the end so earlier offsets stay valid.
fn apply(source: &str, mut edits: Vec<(std::ops::Range<usize>, String)>) -> String {
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut changed = source.to_owned();
    for (range, text) in edits {
        changed.replace_range(range, &text);
    }
    changed
}

/// Replace several object entries in place. Other entries keep their exact text.
fn replace_objects(
    source: &str,
    scene: &Scene,
    objects: &[SceneObject],
) -> Result<String, SceneEditError> {
    let entries: ObjectEntries<'_> = serde_json::from_str(source).map_err(SceneError::from)?;
    let mut replacements = Vec::new();
    for object in objects {
        let index = scene
            .objects()
            .iter()
            .position(|candidate| candidate.id == object.id)
            .ok_or_else(|| SceneEditError::MissingObject(object.id.clone()))?;
        let text = serde_json::to_string(object).map_err(SceneError::from)?;
        replacements.push((offset(source, entries.objects[index]), text));
    }
    Ok(apply(source, replacements))
}

#[cfg(test)]
#[path = "scene_groups_tests.rs"]
mod tests;

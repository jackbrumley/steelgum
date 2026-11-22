//! Object groups: validation, bounds and edits that keep other scene text intact.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::scene_edit::{SceneEditError, unique_id};
use crate::{
    Behavior, FIRST_GROUP_VERSION, Scene, SceneError, SceneGroup, SceneObject, valid_id, valid_name,
};

/// An edit to the groups in one scene.
#[derive(Clone, Debug, PartialEq)]
pub enum GroupEdit {
    /// Start a new group from one or more objects, taking them out of other groups.
    Create { objects: Vec<String> },
    /// Move objects into a group, or out of their groups with `None`.
    Assign {
        objects: Vec<String>,
        group: Option<String>,
    },
    /// Move every member by the same offset.
    Move { group: String, offset: [f32; 3] },
    /// Copy every member into a new group beside the original.
    Duplicate { group: String },
    /// Remove the group and keep its objects.
    Ungroup { group: String },
}

pub(crate) fn validate(
    groups: &[SceneGroup],
    objects: &HashSet<&String>,
) -> Result<(), SceneError> {
    let mut ids = HashSet::new();
    let mut listed = HashSet::new();
    for group in groups {
        let valid = valid_id(&group.id)
            && !objects.contains(&group.id)
            && ids.insert(group.id.as_str())
            && valid_name(&group.name)
            && !group.members.is_empty()
            && group
                .members
                .iter()
                .all(|member| objects.contains(member) && listed.insert(member.as_str()));
        if !valid {
            return Err(SceneError::InvalidGroup(group.id.clone()));
        }
    }
    Ok(())
}

impl Scene {
    /// The box that encloses every member of a group, as a center and size.
    pub fn group_bounds(&self, id: &str) -> Option<([f32; 3], [f32; 3])> {
        let group = self.group(id)?;
        let mut low = [f32::INFINITY; 3];
        let mut high = [f32::NEG_INFINITY; 3];
        for object in group
            .members
            .iter()
            .filter_map(|member| self.object(member))
        {
            for axis in 0..3 {
                low[axis] = low[axis].min(object.center[axis] - object.size[axis] / 2.);
                high[axis] = high[axis].max(object.center[axis] + object.size[axis] / 2.);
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
        GroupEdit::Create { objects } => {
            let objects = existing(scene, objects)?;
            let first = scene.object(&objects[0]).expect("checked object");
            let name = format!("{} group", first.display_name());
            let group = SceneGroup {
                id: unique_id(scene, "group"),
                name: if valid_name(&name) {
                    name
                } else {
                    "Group".into()
                },
                members: objects.clone(),
            };
            for object in &objects {
                remove_member(&mut groups, object);
            }
            let id = group.id.clone();
            groups.push(group);
            Ok((write_groups(source, &groups)?, id))
        }
        GroupEdit::Assign { objects, group } => {
            let objects = existing(scene, objects)?;
            if let Some(group) = &group
                && scene.group(group).is_none()
            {
                return Err(missing_group(group));
            }
            let selected = group.clone().unwrap_or_else(|| objects[0].clone());
            // Objects already in the target stay put, so the target never empties.
            let moving: Vec<String> = objects
                .into_iter()
                .filter(|object| {
                    scene.group_of(object).map(|current| &current.id) != group.as_ref()
                })
                .collect();
            if moving.is_empty() {
                return Ok((source.to_owned(), selected));
            }
            for object in &moving {
                remove_member(&mut groups, object);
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
            let members = &scene
                .group(&group)
                .ok_or_else(|| missing_group(&group))?
                .members;
            let moved: Vec<SceneObject> = members
                .iter()
                .filter_map(|member| scene.object(member))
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
            let original = scene.group(&group).ok_or_else(|| missing_group(&group))?;
            let (_, size) = scene
                .group_bounds(&group)
                .ok_or_else(|| missing_group(&group))?;
            duplicate(source, scene, original, size[0] + 0.25)
        }
        GroupEdit::Ungroup { group } => {
            let before = groups.len();
            groups.retain(|candidate| candidate.id != group);
            if groups.len() == before {
                return Err(missing_group(&group));
            }
            Ok((write_groups(source, &groups)?, group))
        }
    }
}

/// The requested objects without repeats, each checked to exist.
fn existing(scene: &Scene, objects: Vec<String>) -> Result<Vec<String>, SceneEditError> {
    let mut seen = HashSet::new();
    let objects: Vec<String> = objects
        .into_iter()
        .filter(|object| seen.insert(object.clone()))
        .collect();
    if objects.is_empty() {
        return Err(SceneEditError::NoObjects);
    }
    if let Some(missing) = objects.iter().find(|object| scene.object(object).is_none()) {
        return Err(SceneEditError::MissingObject(missing.clone()));
    }
    Ok(objects)
}

/// Copy a group's members side by side and keep door triggers pointed inside the copy.
fn duplicate(
    source: &str,
    scene: &Scene,
    original: &SceneGroup,
    shift: f32,
) -> Result<(String, String), SceneEditError> {
    let mut taken: HashSet<String> = HashSet::new();
    let mut fresh = |prefix: String| {
        let id = (1..)
            .map(|number| format!("{prefix}-{number}"))
            .find(|id| {
                scene.object(id).is_none() && scene.group(id).is_none() && !taken.contains(id)
            })
            .expect("a finite scene cannot occupy all IDs");
        taken.insert(id.clone());
        id
    };
    let renamed: HashMap<&str, String> = original
        .members
        .iter()
        .map(|member| (member.as_str(), fresh(format!("{member}-copy"))))
        .collect();
    let group = SceneGroup {
        id: fresh("group".into()),
        name: copy_name(&original.name),
        members: original
            .members
            .iter()
            .map(|member| renamed[member.as_str()].clone())
            .collect(),
    };
    let mut changed = source.to_owned();
    for member in &original.members {
        let mut copy = scene
            .object(member)
            .cloned()
            .ok_or_else(|| SceneEditError::MissingObject(member.clone()))?;
        copy.id = renamed[member.as_str()].clone();
        copy.center[0] += shift;
        if let Some(Behavior::OpenDoorOnEnter { target, .. }) = &mut copy.behavior
            && let Some(copied) = renamed.get(target.as_str())
        {
            target.clone_from(copied);
        }
        changed = crate::scene_edit::append_object(&changed, &copy)?;
    }
    let mut groups = scene.groups().to_vec();
    let id = group.id.clone();
    groups.push(group);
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

/// Take an object out of its group and drop the group if it is now empty.
pub(crate) fn remove_member(groups: &mut Vec<SceneGroup>, object: &str) {
    for group in groups.iter_mut() {
        group.members.retain(|member| member != object);
    }
    groups.retain(|group| !group.members.is_empty());
}

/// Put a copied object in the same group as its source.
pub(crate) fn add_beside(groups: &mut [SceneGroup], source: &str, copy: &str) -> bool {
    let Some(group) = groups
        .iter_mut()
        .find(|group| group.members.iter().any(|member| member == source))
    else {
        return false;
    };
    group.members.push(copy.to_owned());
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
    #[serde(borrow)]
    version: &'a RawValue,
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
/// Writing groups into a version 1 scene raises it to the first group version.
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
    let mut edits = vec![match layout.groups {
        Some(existing) => (offset(source, existing), list),
        None => {
            let separator = if indent.is_empty() { " " } else { "\n" };
            (key..key, format!("\"groups\": {list},{separator}{indent}"))
        }
    }];
    let current: u32 = serde_json::from_str(layout.version.get()).map_err(SceneError::from)?;
    if !groups.is_empty() && current < FIRST_GROUP_VERSION {
        edits.push((
            offset(source, layout.version),
            FIRST_GROUP_VERSION.to_string(),
        ));
    }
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

//! Validated edits of authored scene properties.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use thiserror::Error;

use crate::object_properties::PropertyValue;
use crate::{Behavior, Scene, SceneError, SceneObject, valid_name};

pub use crate::scene_groups::GroupEdit;

#[derive(Debug, Error)]
pub enum SceneEditError {
    #[error("scene path {0:?} must refer to a file inside the worktree")]
    InvalidPath(PathBuf),
    #[error("object {0:?} is missing from the working scene")]
    MissingObject(String),
    #[error("group {0:?} is missing from the working scene")]
    MissingGroup(String),
    #[error("select at least one object")]
    NoObjects,
    #[error("group {0:?} cannot hold itself or a group that contains it")]
    GroupCycle(String),
    #[error("the scene changed on disk. Refresh the scene and try again")]
    Stale,
    #[error("could not access the scene at {path}: {source}")]
    Access { path: PathBuf, source: io::Error },
    #[error("No space for a box near the viewport centre.")]
    NoSpace,
    #[error(transparent)]
    InvalidScene(#[from] SceneError),
    #[error(transparent)]
    InvalidLink(#[from] crate::scene_links::LinkError),
    #[error(transparent)]
    InvalidProperty(#[from] crate::object_properties::PropertyError),
    #[error("could not read the project's object property declarations: {0}")]
    Manifest(String),
    #[error("{0}")]
    Batch(String),
    #[error(transparent)]
    Material(#[from] crate::materials::MaterialError),
}

pub type RenameError = SceneEditError;

#[derive(Clone, Debug, PartialEq)]
pub struct ObjectProperties {
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub color: [u8; 3],
    pub solid: bool,
    pub behavior: Option<Behavior>,
    /// Typed gameplay values. An edit replaces the whole map.
    pub properties: BTreeMap<String, PropertyValue>,
}

impl From<&SceneObject> for ObjectProperties {
    fn from(object: &SceneObject) -> Self {
        Self {
            center: object.center,
            size: object.size,
            color: object.color,
            solid: object.solid,
            behavior: object.behavior.clone(),
            properties: object.properties.clone(),
        }
    }
}

pub enum SceneEdit {
    Rename {
        id: String,
        name: String,
    },
    AddBox {
        target: [f32; 3],
    },
    Delete {
        id: String,
    },
    Duplicate {
        id: String,
    },
    Properties {
        id: String,
        properties: ObjectProperties,
    },
    Group(crate::scene_groups::GroupEdit),
    /// Set or clear the surface material of several objects in one edit.
    Material {
        ids: Vec<String>,
        material: Option<String>,
    },
}

/// The exact bytes on either side of an editor operation, used for safe history.
pub struct SceneEditReceipt {
    pub before: String,
    pub after: String,
    pub object_id: String,
}

pub fn apply_scene_edit(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    command: SceneEdit,
) -> Result<SceneEditReceipt, SceneEditError> {
    // Typed values are checked against the project's declarations before writing.
    let checked_properties = match &command {
        SceneEdit::Properties { id, properties } if !properties.properties.is_empty() => {
            Some(id.clone())
        }
        _ => None,
    };
    if let SceneEdit::Material {
        material: Some(material),
        ..
    } = &command
    {
        crate::materials::require(worktree, material)?;
    }
    let destination = match &command {
        SceneEdit::Properties { properties, .. } => match &properties.behavior {
            Some(Behavior::EnterScene { scene, arrival }) => Some((scene.clone(), arrival.clone())),
            _ => None,
        },
        _ => None,
    };
    let (after, object_id) = edit_scene(worktree, scene_path, expected, |source| {
        let (changed, id) = edit_text(source, command)?;
        if let Some(object_id) = &checked_properties {
            let definitions = crate::project::ProjectManifest::discover(worktree)
                .map_err(|error| SceneEditError::Manifest(error.to_string()))?
                .map(|manifest| manifest.object_properties)
                .unwrap_or_default();
            let scene = Scene::from_json(&changed)?;
            let object = scene
                .object(object_id)
                .ok_or_else(|| SceneEditError::MissingObject(object_id.clone()))?;
            crate::object_properties::validate_object(&definitions, object)?;
        }
        if let Some((destination, arrival)) = destination {
            let target = if destination == scene_path {
                Scene::from_json(&changed)?
            } else {
                crate::scene_links::read_scene(worktree, &destination)?.scene
            };
            crate::scene_links::arrival(&target, &arrival)?;
        }
        Ok((changed.clone(), (changed, id)))
    })?;
    Ok(SceneEditReceipt {
        before: expected.to_owned(),
        after,
        object_id,
    })
}

/// Publish a previously reviewed snapshot, typically for undo and redo.
pub fn restore_scene(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    next: &str,
) -> Result<(), SceneEditError> {
    edit_scene(worktree, scene_path, expected, |_| {
        Ok((next.to_owned(), ()))
    })
}

pub fn rename_object(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    id: &str,
    name: &str,
) -> Result<(), RenameError> {
    apply_scene_edit(
        worktree,
        scene_path,
        expected,
        SceneEdit::Rename {
            id: id.into(),
            name: name.into(),
        },
    )
    .map(drop)
}

pub fn add_box(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    target: [f32; 3],
) -> Result<String, SceneEditError> {
    apply_scene_edit(worktree, scene_path, expected, SceneEdit::AddBox { target })
        .map(|receipt| receipt.object_id)
}

pub fn delete_object(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    id: &str,
) -> Result<(), SceneEditError> {
    apply_scene_edit(
        worktree,
        scene_path,
        expected,
        SceneEdit::Delete { id: id.into() },
    )
    .map(drop)
}

pub(crate) fn edit_text(
    source: &str,
    command: SceneEdit,
) -> Result<(String, String), SceneEditError> {
    let scene = Scene::from_json(source)?;
    match command {
        SceneEdit::Rename { id, name } => {
            let name = name.trim();
            if !valid_name(name) {
                return Err(SceneError::InvalidName(id).into());
            }
            if scene.group(&id).is_some() {
                return Ok((crate::scene_groups::rename(source, &scene, &id, name)?, id));
            }
            Ok((rename_text(source, &id, name)?, id))
        }
        SceneEdit::AddBox { target } => {
            let object = SceneObject {
                id: unique_id(&scene, "box"),
                name: Some("Box".into()),
                center: box_center(&scene, target).ok_or(SceneEditError::NoSpace)?,
                size: [1.; 3],
                color: [131, 162, 202],
                solid: true,
                rotation: None,
                behavior: None,
                properties: BTreeMap::new(),
                material: None,
            };
            Ok((append_object(source, &object)?, object.id))
        }
        SceneEdit::Delete { id } => {
            let (start, end) = object_range(source, &scene, &id)?;
            let changed = crate::file_edit::remove_json(source, start, end);
            let mut groups = scene.groups().to_vec();
            crate::scene_groups::remove_member(&mut groups, &id);
            // Glue settings may name the object as a piece or as an anchor.
            crate::scene_structures::forget_object(&mut groups, &id);
            if groups == scene.groups() {
                return Ok((changed, id));
            }
            Ok((crate::scene_groups::write_groups(&changed, &groups)?, id))
        }
        SceneEdit::Duplicate { id } => {
            let mut object = scene
                .object(&id)
                .cloned()
                .ok_or(SceneEditError::MissingObject(id.clone()))?;
            object.id = unique_id(&scene, &format!("{id}-copy"));
            let x = object.size[0];
            object.center[0] += x + 0.25;
            let changed = append_object(source, &object)?;
            let mut groups = scene.groups().to_vec();
            if !crate::scene_groups::add_beside(&mut groups, &id, &object.id) {
                return Ok((changed, object.id));
            }
            Ok((
                crate::scene_groups::write_groups(&changed, &groups)?,
                object.id,
            ))
        }
        SceneEdit::Properties { id, properties } => {
            let (start, end) = object_range(source, &scene, &id)?;
            let mut object = scene.object(&id).expect("validated object range").clone();
            let ObjectProperties {
                center,
                size,
                color,
                solid,
                behavior,
                properties,
            } = properties;
            object.center = center;
            object.size = size;
            object.color = color;
            object.solid = solid;
            object.behavior = behavior;
            object.properties = properties;
            if scene.object(&id) == Some(&object) {
                return Ok((source.to_owned(), id));
            }
            // Replace only the selected entry. Other objects retain their exact source text.
            let replacement = serde_json::to_string(&object).map_err(SceneError::from)?;
            let mut changed = source.to_owned();
            changed.replace_range(start..end, &replacement);
            if !object.properties.is_empty() {
                changed = raise_version(&changed, crate::FIRST_PROPERTIES_VERSION)?;
            }
            Ok((changed, id))
        }
        SceneEdit::Group(edit) => crate::scene_groups::edit(source, &scene, edit),
        SceneEdit::Material { ids, material } => {
            crate::materials::assign(source, &scene, &ids, material.as_deref())
        }
    }
}

/// Raise the scene's `version` to at least `minimum`, keeping all other text.
pub(crate) fn raise_version(source: &str, minimum: u32) -> Result<String, SceneEditError> {
    #[derive(Deserialize)]
    struct Version<'a> {
        #[serde(borrow)]
        version: &'a RawValue,
    }
    let layout: Version<'_> = serde_json::from_str(source).map_err(SceneError::from)?;
    let current: u32 = serde_json::from_str(layout.version.get()).map_err(SceneError::from)?;
    if current >= minimum {
        return Ok(source.to_owned());
    }
    let start = layout.version.get().as_ptr().addr() - source.as_ptr().addr();
    let mut changed = source.to_owned();
    changed.replace_range(
        start..start + layout.version.get().len(),
        &minimum.to_string(),
    );
    Ok(changed)
}

/// The first free `prefix-N` ID. Objects and groups share one ID space.
pub(crate) fn unique_id(scene: &Scene, prefix: &str) -> String {
    (1..)
        .map(|number| format!("{prefix}-{number}"))
        .find(|id| scene.object(id).is_none() && scene.group(id).is_none())
        .expect("a finite scene cannot occupy all IDs")
}

pub(crate) fn append_object(source: &str, object: &SceneObject) -> Result<String, SceneEditError> {
    #[derive(Deserialize)]
    struct Layout<'a> {
        #[serde(borrow)]
        objects: &'a RawValue,
    }
    let layout: Layout<'_> = serde_json::from_str(source).map_err(SceneError::from)?;
    let array = layout.objects.get();
    let offset = array.as_ptr().addr() - source.as_ptr().addr();
    let mut changed = source.to_owned();
    let entry = serde_json::to_string(object).map_err(SceneError::from)?;
    let occupied = !array[1..array.len() - 1].trim().is_empty();
    crate::file_edit::append_json(&mut changed, offset..offset + array.len(), &entry, occupied);
    Ok(changed)
}

pub(crate) fn object_range(
    source: &str,
    scene: &Scene,
    id: &str,
) -> Result<(usize, usize), SceneEditError> {
    let index = scene
        .objects()
        .iter()
        .position(|object| object.id == id)
        .ok_or_else(|| SceneEditError::MissingObject(id.into()))?;
    let layout: ObjectLayout<'_> = serde_json::from_str(source).map_err(SceneError::from)?;
    let object = layout.objects[index].get();
    let start = object.as_ptr().addr() - source.as_ptr().addr();
    Ok((start, start + object.len()))
}

fn box_center(scene: &Scene, target: [f32; 3]) -> Option<[f32; 3]> {
    if !target.iter().all(|coordinate| coordinate.is_finite()) {
        return None;
    }
    let [x, y, z] = target;
    (0_i32..=5).find_map(|radius| {
        (-radius..=radius)
            .flat_map(|dx| (-radius..=radius).map(move |dz| (dx, dz)))
            .filter(|(dx, dz)| dx.abs().max(dz.abs()) == radius)
            .find_map(|(dx, dz)| {
                let x = x + dx as f32 * 1.25;
                let z = z + dz as f32 * 1.25;
                let floor = scene
                    .objects()
                    .iter()
                    .filter(|object| object.solid && object.overlaps_footprint([x, z], 0.5))
                    .map(|object| object.center[1] + object.size[1] / 2.)
                    .filter(|top| *top <= y + 0.1)
                    .reduce(f32::max)
                    .unwrap_or(0.);
                let center = [x, floor + 0.5, z];
                scene
                    .objects()
                    .iter()
                    .all(|object| {
                        (0..3).any(|axis| {
                            (center[axis] - object.center[axis]).abs()
                                >= 0.5 + object.size[axis] / 2.
                        })
                    })
                    .then_some(center)
            })
    })
}

pub(crate) fn edit_scene<T>(
    worktree: &Path,
    scene_path: &Path,
    expected: &str,
    edit: impl FnOnce(&str) -> Result<(String, T), SceneEditError>,
) -> Result<T, SceneEditError> {
    if scene_path.as_os_str().is_empty()
        || !scene_path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(RenameError::InvalidPath(scene_path.to_owned()));
    }
    let root = worktree
        .canonicalize()
        .map_err(|source| access(worktree, source))?;
    let requested = root.join(scene_path);
    let target = requested
        .canonicalize()
        .map_err(|source| access(&requested, source))?;
    if !target.starts_with(&root) {
        return Err(RenameError::InvalidPath(scene_path.to_owned()));
    }
    verify_unchanged(&target, expected)?;
    let (changed, result) = edit(expected)?;
    if changed == expected {
        return Ok(result);
    }
    Scene::from_json(&changed)?;

    if !crate::file_edit::replace_unchanged(
        &requested,
        &target,
        expected.as_bytes(),
        changed.as_bytes(),
    )
    .map_err(|source| access(&target, source))?
    {
        return Err(RenameError::Stale);
    }
    Ok(result)
}

fn access(path: &Path, source: io::Error) -> RenameError {
    RenameError::Access {
        path: path.to_owned(),
        source,
    }
}

fn verify_unchanged(path: &Path, expected: &str) -> Result<(), RenameError> {
    let current = fs::read(path).map_err(|source| access(path, source))?;
    if current != expected.as_bytes() {
        return Err(RenameError::Stale);
    }
    Ok(())
}

#[derive(Deserialize)]
struct ObjectLayout<'a> {
    #[serde(borrow)]
    objects: Vec<&'a RawValue>,
}

#[derive(Deserialize)]
struct NameLayout<'a> {
    #[serde(borrow, default, deserialize_with = "present_name")]
    name: Option<&'a RawValue>,
}

// Preserve the distinction between a missing field and an explicitly null value.
fn present_name<'de, D>(deserializer: D) -> Result<Option<&'de RawValue>, D::Error>
where
    D: Deserializer<'de>,
{
    <&RawValue>::deserialize(deserializer).map(Some)
}

fn rename_text(source: &str, id: &str, name: &str) -> Result<String, RenameError> {
    let scene = Scene::from_json(source)?;
    let index = scene
        .objects()
        .iter()
        .position(|object| object.id == id)
        .ok_or_else(|| RenameError::MissingObject(id.to_owned()))?;
    if scene.objects()[index].name.as_deref() == Some(name) {
        return Ok(source.to_owned());
    }
    let layout: ObjectLayout<'_> = serde_json::from_str(source).map_err(SceneError::from)?;
    let object = layout.objects[index].get();
    let layout: NameLayout<'_> = serde_json::from_str(object).map_err(SceneError::from)?;
    let serialized_name = serde_json::to_string(name).map_err(SceneError::from)?;
    let mut changed = source.to_owned();
    if let Some(name) = layout.name {
        let old = name.get();
        let offset = old.as_ptr().addr() - source.as_ptr().addr();
        changed.replace_range(offset..offset + old.len(), &serialized_name);
    } else {
        let offset = object.as_ptr().addr() - source.as_ptr().addr() + 1;
        let fields = &object[1..];
        let indentation = &fields[..fields.len() - fields.trim_start().len()];
        changed.insert_str(
            offset,
            &format!("{indentation}\"name\": {serialized_name},"),
        );
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str = "{\"version\":1,\"objects\":[\n  {\"id\":\"plate\",\"center\":[0,0,1],\"size\":[2,3,4],\"color\":[3,2,1],\"solid\":false}\n]}\n";

    #[test]
    fn edits_duplicates_and_restores_objects_without_overwriting_external_changes() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = Path::new("room.json");
        std::fs::write(root.join(path), ORIGINAL).unwrap();
        let door = apply_scene_edit(
            root,
            path,
            ORIGINAL,
            SceneEdit::AddBox {
                target: [3., 0., 0.],
            },
        )
        .unwrap();
        let source = Scene::from_json(&door.after).unwrap();
        let mut properties = ObjectProperties::from(source.object("plate").unwrap());
        properties.color = [20, 170, 64];
        properties.size = [2., 0.2, 2.];
        properties.behavior = Some(Behavior::OpenDoorOnEnter {
            target: door.object_id.clone(),
            lift: 2.,
        });
        let edited = apply_scene_edit(
            root,
            path,
            &door.after,
            SceneEdit::Properties {
                id: "plate".into(),
                properties,
            },
        )
        .unwrap();
        let duplicated = apply_scene_edit(
            root,
            path,
            &edited.after,
            SceneEdit::Duplicate { id: "plate".into() },
        )
        .unwrap();
        assert_eq!(duplicated.object_id, "plate-copy-1");
        let scene = Scene::from_json(&duplicated.after).unwrap();
        assert_eq!(
            scene.object("plate-copy-1").unwrap().behavior,
            scene.object("plate").unwrap().behavior
        );
        assert!(delete_object(root, path, &duplicated.after, &door.object_id).is_err());
        restore_scene(root, path, &duplicated.after, &duplicated.before).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join(path)).unwrap(),
            edited.after
        );
        restore_scene(root, path, &duplicated.before, &duplicated.after).unwrap();
        let external = format!("\n{}", duplicated.after);
        std::fs::write(root.join(path), &external).unwrap();
        assert!(matches!(
            restore_scene(root, path, &duplicated.after, &duplicated.before),
            Err(SceneEditError::Stale)
        ));
        assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), external);
    }

    #[test]
    fn typed_properties_raise_the_scene_version_and_must_match_the_declarations() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = Path::new("room.json");
        std::fs::write(root.join(path), ORIGINAL).unwrap();
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"version":1,"name":"Test","scene":"room.json","runner":null,"assets":null,
                "object_properties":[{"id":"cover","label":"Cover","kind":"choice","choices":["screen","shield"]}]}"#,
        )
        .unwrap();
        let plate = Scene::from_json(ORIGINAL).unwrap();
        let mut properties = ObjectProperties::from(plate.object("plate").unwrap());
        properties
            .properties
            .insert("cover".into(), PropertyValue::Text("glass".into()));
        let edit = |properties: ObjectProperties| {
            apply_scene_edit(
                root,
                path,
                ORIGINAL,
                SceneEdit::Properties {
                    id: "plate".into(),
                    properties,
                },
            )
        };
        let error = edit(properties.clone()).err().unwrap().to_string();
        assert!(error.contains("one of screen, shield"), "{error}");
        assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), ORIGINAL);

        properties
            .properties
            .insert("cover".into(), PropertyValue::Text("shield".into()));
        let receipt = edit(properties).unwrap();
        assert!(
            receipt.after.starts_with("{\"version\":3,"),
            "{}",
            receipt.after
        );
        let saved = Scene::from_json(&receipt.after).unwrap();
        assert_eq!(
            saved.object("plate").unwrap().properties["cover"],
            PropertyValue::Text("shield".into())
        );
    }

    #[test]
    fn adds_a_box_near_the_target_and_rejects_stale_scene_text() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let path = Path::new("scene.json");
        std::fs::write(root.join(path), ORIGINAL).unwrap();
        let first = add_box(root, path, ORIGINAL, [6., 0., 2.]).unwrap();
        let edited = std::fs::read_to_string(root.join(path)).unwrap();
        let scene = Scene::from_json(&edited).unwrap();
        assert_eq!(scene.object(&first).unwrap().center, [6., 0.5, 2.]);
        assert!(edited.starts_with(ORIGINAL.trim_end_matches("\n]}\n")));
        assert!(matches!(
            add_box(root, path, ORIGINAL, [6., 0., 2.]),
            Err(SceneEditError::Stale)
        ));
        let second = add_box(root, path, &edited, [6., 0., 2.]).unwrap();
        let scene = Scene::from_json(&std::fs::read_to_string(root.join(path)).unwrap()).unwrap();
        assert_ne!(first, second);
        assert_ne!(scene.object(&second).unwrap().center, [6., 0.5, 2.]);
        let current = std::fs::read_to_string(root.join(path)).unwrap();
        assert!(matches!(
            delete_object(root, path, ORIGINAL, &first),
            Err(SceneEditError::Stale)
        ));
        delete_object(root, path, &current, &first).unwrap();
        let current = std::fs::read_to_string(root.join(path)).unwrap();
        let scene = Scene::from_json(&current).unwrap();
        assert!(scene.object(&first).is_none());
        assert!(scene.object(&second).is_some());
        assert!(scene.object("plate").is_some());
    }

    #[test]
    fn changes_only_the_name_and_keeps_the_stable_id() {
        let directory = tempfile::tempdir().unwrap();
        let path = Path::new("scene.json");
        let disk_path = directory.path().join(path);
        fs::write(&disk_path, ORIGINAL).unwrap();

        rename_object(directory.path(), path, ORIGINAL, "plate", "Lever α").unwrap();
        let text = fs::read_to_string(disk_path).unwrap();
        assert_eq!(
            text,
            ORIGINAL.replace("{\"id\"", "{\"name\": \"Lever α\",\"id\"")
        );
        let scene = Scene::from_json(&text).unwrap();
        assert_eq!(scene.object("plate").unwrap().display_name(), "Lever α");
    }

    #[test]
    fn refuses_to_overwrite_an_external_edit() {
        let directory = tempfile::tempdir().unwrap();
        let path = Path::new("scene.json");
        let disk_path = directory.path().join(path);
        let edited = ORIGINAL.replace("[3,2,1]", "[0,2,1]");
        fs::write(&disk_path, &edited).unwrap();

        let result = rename_object(directory.path(), path, ORIGINAL, "plate", "New name");
        assert!(matches!(result, Err(RenameError::Stale)));
        assert_eq!(fs::read_to_string(disk_path).unwrap(), edited);
    }

    #[test]
    fn replaces_an_explicit_null_without_adding_a_duplicate_key() {
        let text = ORIGINAL.replace("{\"id\"", "{\"name\":null,\"id\"");
        let changed = rename_text(&text, "plate", "A \"quote\"").unwrap();
        let scene = Scene::from_json(&changed).unwrap();
        assert_eq!(scene.object("plate").unwrap().display_name(), "A \"quote\"");
    }
}

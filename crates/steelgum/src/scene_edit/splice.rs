//! Scene edits written into the scene's own text, so the rest of the file
//! keeps its layout, key order and formatting byte for byte.

use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

use super::{RenameError, SceneEditError};
use crate::{Scene, SceneError, SceneObject};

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

pub(super) fn rename_text(source: &str, id: &str, name: &str) -> Result<String, RenameError> {
    let scene = Scene::draft(source)?;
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

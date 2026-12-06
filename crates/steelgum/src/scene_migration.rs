//! The scene migration from version 6 to 7: the file header, the scene's
//! own UUID, a UUID for every object and group, and references stored as
//! UUIDs.
//!
//! Every UUID derives from the project UUID and the label or path it
//! replaces (`docs/data-formats.md`, "Deterministic IDs for existing
//! records"), so every branch writes the same bytes:
//!
//! - the scene: `steelgum/file/PATH`, the rule for every file;
//! - an object or group: `steelgum/object/PATH/LABEL`, PATH being its scene;
//! - a material: `steelgum/material/LABEL`, as `materials.json` derives it.
//!
//! A reference to a label the scene does not define is refused, because
//! version 6 refused such a scene too. An exit's arrival names an object of
//! another scene, so its UUID derives from that scene's path and label and
//! the project-wide validation checks it.

use std::collections::HashSet;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::identity::Uuid;
use crate::identity::files::{self, slash_path};
use crate::kinds::MigrationContext;

/// The record kind objects and groups derive their UUIDs with.
pub(crate) const OBJECT_RECORD: &str = "object";
/// The record kind `materials.json` derives material UUIDs with.
const MATERIAL_RECORD: &str = "material";

/// The UUID the migration gives an object or group labelled `label` in the
/// scene at `scene`.
pub(crate) fn derived_object(project: Uuid, scene: &Path, label: &str) -> Uuid {
    Uuid::derive(project, OBJECT_RECORD, Some(&slash_path(scene)), label)
}

pub(crate) fn upgrade_from_v6(
    value: &mut Value,
    context: &MigrationContext<'_>,
) -> Result<(), String> {
    let project = context.project()?;
    let here = context.document;
    let scene = value
        .as_object_mut()
        .ok_or("the scene is not a JSON object")?;
    scene.insert("uuid".into(), json!(files::derive(project, here)));
    let labels = labels(scene)?;
    let object = |label: &str, pointer: &str| -> Result<Value, String> {
        if !labels.contains(label) {
            return Err(format!(
                "{pointer} names {label:?}, which the scene does not define"
            ));
        }
        Ok(json!(derived_object(project, here, label)))
    };
    if let Some(objects) = scene.get_mut("objects") {
        let objects = objects.as_array_mut().ok_or("/objects is not an array")?;
        for (at, entry) in objects.iter_mut().enumerate() {
            let base = format!("/objects/{at}");
            let entry = record(entry, &base)?;
            let id = label(entry, &base)?;
            entry.insert("uuid".into(), json!(derived_object(project, here, &id)));
            if let Some(material) = entry.get_mut("material") {
                let name = text(material, &format!("{base}/material"))?;
                *material = json!(Uuid::derive(project, MATERIAL_RECORD, None, &name));
            }
            let Some(behavior) = entry.get_mut("behavior") else {
                continue;
            };
            let behavior = record(behavior, &format!("{base}/behavior"))?;
            if let Some(target) = behavior.get_mut("target") {
                let pointer = format!("{base}/behavior/target");
                *target = object(&text(target, &pointer)?, &pointer)?;
            }
            if let Some(destination) = behavior.get("scene") {
                let destination = text(destination, &format!("{base}/behavior/scene"))?;
                let destination = Path::new(&destination);
                let arrival = behavior
                    .get("arrival")
                    .ok_or_else(|| format!("{base}/behavior/arrival is missing"))?;
                let arrival = text(arrival, &format!("{base}/behavior/arrival"))?;
                behavior.insert("scene".into(), json!(files::derive(project, destination)));
                behavior.insert(
                    "arrival".into(),
                    json!(derived_object(project, destination, &arrival)),
                );
            }
        }
    }
    if let Some(groups) = scene.get_mut("groups") {
        let groups = groups.as_array_mut().ok_or("/groups is not an array")?;
        for (at, entry) in groups.iter_mut().enumerate() {
            let base = format!("/groups/{at}");
            let entry = record(entry, &base)?;
            let id = label(entry, &base)?;
            entry.insert("uuid".into(), json!(derived_object(project, here, &id)));
            if let Some(members) = entry.get_mut("members") {
                let members = members
                    .as_array_mut()
                    .ok_or_else(|| format!("{base}/members is not an array"))?;
                for (index, member) in members.iter_mut().enumerate() {
                    let pointer = format!("{base}/members/{index}");
                    *member = object(&text(member, &pointer)?, &pointer)?;
                }
            }
            let Some(structure) = entry.get_mut("structure") else {
                continue;
            };
            let structure = record(structure, &format!("{base}/structure"))?;
            if let Some(densities) = structure.get_mut("densities") {
                let pointer = format!("{base}/structure/densities");
                let densities = densities
                    .as_object_mut()
                    .ok_or_else(|| format!("{pointer} is not an object"))?;
                let mut keyed = Map::new();
                for (piece, density) in std::mem::take(densities) {
                    if !labels.contains(&piece) {
                        return Err(format!(
                            "{pointer}/{piece} names {piece:?}, which the scene does not define"
                        ));
                    }
                    let key = derived_object(project, here, &piece).to_string();
                    keyed.insert(key, density);
                }
                *densities = keyed;
            }
            if let Some(bonds) = structure.get_mut("bonds") {
                let bonds = bonds
                    .as_array_mut()
                    .ok_or_else(|| format!("{base}/structure/bonds is not an array"))?;
                for (index, bond) in bonds.iter_mut().enumerate() {
                    let pointer = format!("{base}/structure/bonds/{index}/between");
                    let ends = bond
                        .get_mut("between")
                        .and_then(Value::as_array_mut)
                        .ok_or_else(|| format!("{pointer} is not an array"))?;
                    for (end, piece) in ends.iter_mut().enumerate() {
                        let pointer = format!("{pointer}/{end}");
                        *piece = object(&text(piece, &pointer)?, &pointer)?;
                    }
                }
            }
        }
    }
    Ok(())
}

/// The labels of the scene's objects and groups, which references may name.
fn labels(scene: &Map<String, Value>) -> Result<HashSet<String>, String> {
    let mut labels = HashSet::new();
    for list in ["objects", "groups"] {
        let Some(entries) = scene.get(list) else {
            continue;
        };
        let entries = entries
            .as_array()
            .ok_or_else(|| format!("/{list} is not an array"))?;
        for (at, entry) in entries.iter().enumerate() {
            let id = entry
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| format!("/{list}/{at}/id is not a string"))?;
            labels.insert(id.to_owned());
        }
    }
    Ok(labels)
}

fn record<'a>(value: &'a mut Value, pointer: &str) -> Result<&'a mut Map<String, Value>, String> {
    value
        .as_object_mut()
        .ok_or_else(|| format!("{pointer} is not an object"))
}

fn label(entry: &Map<String, Value>, pointer: &str) -> Result<String, String> {
    entry
        .get("id")
        .map(|id| text(id, &format!("{pointer}/id")))
        .unwrap_or_else(|| Err(format!("{pointer}/id is missing")))
}

fn text(value: &Value, pointer: &str) -> Result<String, String> {
    value
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("{pointer} is not a string"))
}

/// The text of an upgraded scene, for the fixtures that migrate Steelgum's
/// own scenes; the project upgrade (step F6) writes through it too: `original` with only what the migration
/// changed rewritten, members in the order the scene type writes them. A
/// document the scene type cannot read keeps the order of `upgraded`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn write_upgraded(original: &str, upgraded: Value) -> Result<String, serde_json::Error> {
    use crate::json_text::{Node, Numbers, rewrite};
    let node = match serde_json::from_value::<crate::SceneDocument>(upgraded.clone()) {
        Ok(document) => Node::from_serialize(&document)?,
        Err(_) => Node::from_value(&upgraded),
    };
    rewrite(original, &node, Numbers::F32)
}

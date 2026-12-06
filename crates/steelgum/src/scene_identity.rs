//! Record identity inside a scene: the header check at the boundary, UUID
//! uniqueness, references that must resolve in the scene, lookups by UUID,
//! and the rule that an edit never changes a UUID.
//!
//! Objects and groups share one label space and one UUID space per scene.
//! Every reference inside a scene (group members, trigger targets, structure
//! densities and bonds) stores the target's UUID. A scene exit's arrival
//! names an object in its destination scene, which [`crate::scene_links`]
//! checks across files.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::identity::Uuid;
use crate::kinds::{EngineKind, header};
use crate::{Scene, SceneDocument, SceneError, SceneGroup, SceneObject, kinds};

/// Refuse a scene text that is not the current `steelgum.scene` version
/// before reading anything else, so an older file names the upgrade
/// command rather than a missing field.
pub(crate) fn require_current(source: &str) -> Result<(), SceneError> {
    #[derive(Deserialize)]
    struct Header {
        kind: Option<Value>,
        version: Option<Value>,
    }
    let found: Header = serde_json::from_str(source)?;
    let mut fields = Map::new();
    if let Some(kind) = found.kind {
        fields.insert(header::KIND_FIELD.into(), kind);
    }
    if let Some(version) = found.version {
        fields.insert(header::VERSION_FIELD.into(), version);
    }
    kinds::engine_kind::<SceneDocument>()?.require_current(&Value::Object(fields))?;
    Ok(())
}

/// Every object and group UUID, and the scene's own, names one record.
pub(crate) fn check_unique(scene: &SceneDocument) -> Result<(), SceneError> {
    let mut seen: HashMap<Uuid, &str> = HashMap::from([(scene.uuid, "the scene")]);
    let records = (scene.objects.iter().map(|object| (object.uuid, &object.id)))
        .chain(scene.groups.iter().map(|group| (group.uuid, &group.id)));
    for (uuid, label) in records {
        if let Some(first) = seen.insert(uuid, label) {
            return Err(SceneError::DuplicateUuid {
                uuid,
                first: first.to_owned(),
                second: label.clone(),
            });
        }
    }
    Ok(())
}

/// Every door target and structure reference names a record in the scene.
/// Group members are checked with the groups.
pub(crate) fn check_targets(scene: &Scene) -> Result<(), SceneError> {
    // A group is a record too, so a reference to one is not dangling, but
    // these roles take an object.
    let dangling = |holder: &str, role, uuid| match scene.group_by_uuid(uuid) {
        Some(group) => SceneError::NotAnObject {
            holder: holder.to_owned(),
            role,
            group: group.id.clone(),
        },
        None => SceneError::Dangling {
            holder: holder.to_owned(),
            role,
            uuid,
        },
    };
    // An `activate` target is checked with the scene logic, at its pointer.
    for object in scene.objects() {
        if let Some(crate::Behavior::OpenDoorOnEnter { target, .. }) = object.behavior
            && scene.object_by_uuid(target).is_none()
        {
            return Err(dangling(&object.id, "trigger target", target));
        }
    }
    for group in scene.groups() {
        let Some(structure) = &group.structure else {
            continue;
        };
        for piece in structure.densities.keys() {
            if scene.object_by_uuid(*piece).is_none() {
                return Err(dangling(&group.id, "structure piece density", *piece));
            }
        }
        for end in structure.bonds.iter().flat_map(|bond| &bond.between) {
            if scene.object_by_uuid(*end).is_none() {
                return Err(dangling(&group.id, "structure bond end", *end));
            }
        }
    }
    Ok(())
}

/// Refuse an edit that gives a record that keeps its label a new UUID, or
/// changes the scene's own UUID.
pub(crate) fn check_kept(before: &Scene, after: &Scene) -> Result<(), SceneError> {
    if before.uuid() != after.uuid() {
        return Err(SceneError::UuidChanged("the scene".into()));
    }
    let records = |scene: &Scene| -> BTreeMap<String, Uuid> {
        (scene
            .objects()
            .iter()
            .map(|object| (object.id.clone(), object.uuid)))
        .chain(
            scene
                .groups()
                .iter()
                .map(|group| (group.id.clone(), group.uuid)),
        )
        .collect()
    };
    let old = records(before);
    for (label, uuid) in records(after) {
        if old.get(&label).is_some_and(|kept| *kept != uuid) {
            return Err(SceneError::UuidChanged(format!("{label:?}")));
        }
    }
    Ok(())
}

/// Refuse an operation that leaves a label the scene had before the batch
/// on a record with another UUID: a record deleted and made again under its
/// label. The new record is a new record with a new UUID, and a label names
/// one record for the whole edit, so the batch is refused here, at its
/// operation, in a dry run too, rather than only when the file is written.
pub(crate) fn check_labels_kept(
    original: &[(Uuid, String)],
    after: &Scene,
) -> Result<(), crate::scene_edit::SceneEditError> {
    for (uuid, label) in original {
        match after.uuid_of(label) {
            Some(now) if now != *uuid => {
                return Err(crate::scene_edit::SceneEditError::Batch(format!(
                    "{label:?} named the record {uuid} before this batch, and this operation makes a new record {now} under that label. A new record never takes an old record's UUID, so a batch cannot delete a record and make it again under the same label. Change the existing record with set_object, set_group or assign instead, or give the new record another label"
                )));
            }
            Some(_) | None => {}
        }
    }
    Ok(())
}

impl Scene {
    pub fn object_by_uuid(&self, uuid: Uuid) -> Option<&SceneObject> {
        self.objects().iter().find(|object| object.uuid == uuid)
    }

    pub fn group_by_uuid(&self, uuid: Uuid) -> Option<&SceneGroup> {
        self.groups().iter().find(|group| group.uuid == uuid)
    }

    /// The UUID of the object or group with this label.
    pub fn uuid_of(&self, label: &str) -> Option<Uuid> {
        self.object(label)
            .map(|object| object.uuid)
            .or_else(|| self.group(label).map(|group| group.uuid))
    }

    /// The label of the object or group with this UUID.
    pub fn label_of(&self, uuid: Uuid) -> Option<&str> {
        self.object_by_uuid(uuid)
            .map(|object| object.id.as_str())
            .or_else(|| self.group_by_uuid(uuid).map(|group| group.id.as_str()))
    }

    /// Every object and group UUID with its label.
    pub(crate) fn labels(&self) -> HashMap<Uuid, &str> {
        (self
            .objects()
            .iter()
            .map(|object| (object.uuid, object.id.as_str())))
        .chain(
            self.groups()
                .iter()
                .map(|group| (group.uuid, group.id.as_str())),
        )
        .collect()
    }
}

/// The kind ID scene files store in their header.
pub(crate) fn kind_id() -> &'static str {
    <SceneDocument as EngineKind>::ID.as_str()
}

impl Scene {
    /// A copy of the scene as a new scene file: a new UUID for the scene and
    /// for every object and group, with every reference inside the scene,
    /// including exits that lead back to it, following the copies.
    pub(crate) fn copied(&self) -> Scene {
        let mut document = self.document.clone();
        let mut fresh: HashMap<Uuid, Uuid> = HashMap::from([(document.uuid, Uuid::mint())]);
        for uuid in self.labels().into_keys() {
            fresh.insert(uuid, Uuid::mint());
        }
        let remap = |uuid: &mut Uuid| {
            if let Some(copy) = fresh.get(uuid) {
                *uuid = *copy;
            }
        };
        remap(&mut document.uuid);
        let original = self.uuid();
        for object in &mut document.objects {
            remap(&mut object.uuid);
            match &mut object.behavior {
                Some(crate::Behavior::EnterScene { scene, arrival }) if *scene == original => {
                    remap(scene);
                    remap(arrival);
                }
                Some(crate::Behavior::EnterScene { .. }) | None => {}
                Some(behavior) => {
                    if let Some(target) = behavior.target_mut() {
                        remap(target);
                    }
                }
            }
        }
        for group in &mut document.groups {
            remap(&mut group.uuid);
            group.members.iter_mut().for_each(remap);
            if let Some(structure) = &mut group.structure {
                structure.densities = std::mem::take(&mut structure.densities)
                    .into_iter()
                    .map(|(mut piece, density)| {
                        remap(&mut piece);
                        (piece, density)
                    })
                    .collect();
                for bond in &mut structure.bonds {
                    bond.between.iter_mut().for_each(remap);
                }
            }
        }
        Scene::new(document)
    }
}

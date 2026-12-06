//! The definitions and references a scene file holds. References store
//! UUIDs; each is reported with its target's label.

use std::collections::BTreeMap;
use std::path::Path;

use super::Collector;
use crate::identity::Uuid;
use crate::materials::MaterialLibrary;
use crate::references::{IdKind, RefKind, token};
use crate::{Behavior, Scene};

/// What scene references name outside their own scene: other scenes and
/// their objects, and materials, to report each target's label.
pub(super) struct SceneLabels<'a> {
    pub(super) scenes: &'a BTreeMap<&'a Path, Scene>,
    pub(super) materials: Option<&'a MaterialLibrary>,
    /// Input action labels by UUID, from the manifest's `input` section.
    pub(super) actions: &'a BTreeMap<Uuid, String>,
}

impl SceneLabels<'_> {
    fn scene(&self, uuid: Uuid) -> Option<(&Path, &Scene)> {
        (self.scenes.iter())
            .find(|(_, scene)| scene.uuid() == uuid)
            .map(|(path, scene)| (*path, scene))
    }
}

pub(super) fn scene_references(scene: &Scene, others: &SceneLabels, out: &mut Collector) {
    let here = out.file.to_owned();
    // The scene file itself is a record: its label is its path.
    let path = (here.components())
        .map(|part| part.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/");
    out.identified(
        &path,
        scene.uuid(),
        String::new(),
        RefKind::SceneFile,
        IdKind::Scene,
    );
    let local = |uuid: Uuid| label_or_uuid(scene.label_of(uuid), uuid);
    for (at, object) in scene.objects().iter().enumerate() {
        let base = format!("/objects/{at}");
        out.holder = Some(object.id.clone());
        out.object(
            &object.id,
            format!("{base}/id"),
            RefKind::ObjectDefinition,
            Some(&here),
        );
        out.identify(object.uuid);
        if let Some(target) = object.behavior.as_ref().and_then(Behavior::target) {
            let pointer = format!("{base}/behavior/target");
            out.object(&local(target), pointer, RefKind::TriggerTarget, Some(&here));
            out.identify(target);
        }
        if let Some(interactable) = &object.interactable {
            let action = interactable.action;
            out.identified(
                &label_or_uuid(others.actions.get(&action).map(String::as_str), action),
                action,
                format!("{base}/interactable/action"),
                RefKind::InteractableAction,
                IdKind::InputAction,
            );
        }
        match &object.behavior {
            Some(Behavior::EnterScene {
                scene: destination,
                arrival,
            }) => {
                let (path, label) = match others.scene(*destination) {
                    Some((path, target)) => (
                        Some(path.to_owned()),
                        label_or_uuid(target.label_of(*arrival), *arrival),
                    ),
                    None => (None, arrival.to_string()),
                };
                let scene_label = path.as_ref().map_or_else(
                    || destination.to_string(),
                    |path| path.display().to_string(),
                );
                out.identified(
                    &scene_label,
                    *destination,
                    format!("{base}/behavior/scene"),
                    RefKind::ExitScene,
                    IdKind::Scene,
                );
                out.object(
                    &label,
                    format!("{base}/behavior/arrival"),
                    RefKind::ExitArrival,
                    path.as_deref(),
                );
                out.identify(*arrival);
            }
            Some(Behavior::OpenDoorOnEnter { .. } | Behavior::Activate { .. }) | None => {}
        }
        if let Some(material) = object.material {
            let label = others
                .materials
                .and_then(|library| library.material_by_uuid(material))
                .map(|found| found.id.as_str());
            out.identified(
                &label_or_uuid(label, material),
                material,
                format!("{base}/material"),
                RefKind::MaterialAssignment,
                IdKind::Material,
            );
        }
        for key in object.properties.keys() {
            let pointer = format!("{base}/properties/{}", token(key));
            out.push(
                key,
                pointer,
                RefKind::PropertyValue,
                IdKind::ObjectProperty,
                true,
            );
        }
    }
    for (at, group) in scene.groups().iter().enumerate() {
        let base = format!("/groups/{at}");
        out.holder = Some(group.id.clone());
        out.object(
            &group.id,
            format!("{base}/id"),
            RefKind::GroupDefinition,
            Some(&here),
        );
        out.identify(group.uuid);
        for (index, member) in group.members.iter().enumerate() {
            let pointer = format!("{base}/members/{index}");
            out.object(&local(*member), pointer, RefKind::GroupMember, Some(&here));
            out.identify(*member);
        }
        for key in group.properties.keys() {
            let pointer = format!("{base}/properties/{}", token(key));
            out.push(
                key,
                pointer,
                RefKind::PropertyValue,
                IdKind::ObjectProperty,
                true,
            );
        }
        let Some(structure) = &group.structure else {
            continue;
        };
        for piece in structure.densities.keys() {
            let pointer = format!("{base}/structure/densities/{piece}");
            out.object_key(&local(*piece), pointer, RefKind::StructureDensity, &here);
            out.identify(*piece);
        }
        for (index, bond) in structure.bonds.iter().enumerate() {
            for (end, uuid) in bond.between.iter().enumerate() {
                let pointer = format!("{base}/structure/bonds/{index}/between/{end}");
                out.object(&local(*uuid), pointer, RefKind::StructureBond, Some(&here));
                out.identify(*uuid);
            }
        }
    }
}

/// A target's label, or its UUID when nothing loaded has it.
fn label_or_uuid(label: Option<&str>, uuid: Uuid) -> String {
    label.map_or_else(|| uuid.to_string(), str::to_owned)
}

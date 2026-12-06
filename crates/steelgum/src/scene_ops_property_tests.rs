//! Property tests of scene operation batches on generated scenes. Every
//! batch either applies or is refused with a typed error, and:
//!
//! - an applied result loads, with unique UUIDs, every reference
//!   resolved, and every label still on the record it named before;
//! - the dry run ([`plan_scene_ops`]) gives the text that is written, and
//!   refuses exactly what the apply refuses, with the same message;
//! - a refused batch leaves the file untouched;
//! - undo restores the exact original text, and redo the applied text.

use std::collections::BTreeSet;
use std::path::Path;

use proptest::prelude::*;
use serde_json::Value;

use super::generator_tests::{MANIFEST, SCENE_FILE, SceneSpec, scene_and_batch};
use super::*;
use crate::fuzz;

fn project(scene: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a temporary folder");
    std::fs::create_dir(folder.path().join("scenes")).expect("the scene folder is made");
    std::fs::write(folder.path().join(SCENE_FILE), scene).expect("the scene is written");
    std::fs::write(folder.path().join("steelgum.json"), MANIFEST).expect("the manifest is written");
    folder
}

fn on_disk(folder: &tempfile::TempDir) -> String {
    std::fs::read_to_string(folder.path().join(SCENE_FILE)).expect("the scene reads")
}

/// `text` with every UUID that `original` lacks, which an operation
/// minted, replaced by its order of first appearance. A create mints a
/// new UUIDv7 each time, so a dry run and its apply agree up to these.
fn without_minted(text: &str, original: &str) -> String {
    const LENGTH: usize = 36;
    let mut minted: Vec<&str> = Vec::new();
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let candidate = rest
            .get(..LENGTH)
            .filter(|candidate| Uuid::parse(candidate).is_ok() && !original.contains(*candidate));
        if let Some(uuid) = candidate {
            let index = match minted.iter().position(|seen| *seen == uuid) {
                Some(index) => index,
                None => {
                    minted.push(uuid);
                    minted.len() - 1
                }
            };
            out.push_str(&format!("<minted {index}>"));
            rest = &rest[LENGTH..];
        } else {
            let next = rest.chars().next().expect("rest is not empty");
            out.push(next);
            rest = &rest[next.len_utf8()..];
        }
    }
    out
}

/// The scene loads, no UUID names two records, every reference names a
/// record, and no label moved to another record.
fn check_result(original: &Scene, after: &str) -> Result<(), TestCaseError> {
    let scene = Scene::from_json(after);
    prop_assert!(
        scene.is_ok(),
        "an applied batch does not load: {:?}",
        scene.err()
    );
    let scene = scene.expect("checked above");
    let objects: BTreeSet<Uuid> = scene.objects().iter().map(|object| object.uuid).collect();
    let groups: BTreeSet<Uuid> = scene.groups().iter().map(|group| group.uuid).collect();
    prop_assert_eq!(objects.len(), scene.objects().len(), "object UUIDs repeat");
    prop_assert_eq!(groups.len(), scene.groups().len(), "group UUIDs repeat");
    prop_assert!(objects.is_disjoint(&groups) && !objects.contains(&scene.uuid()));
    prop_assert_eq!(scene.uuid(), original.uuid(), "the scene keeps its UUID");
    for group in scene.groups() {
        for member in &group.members {
            prop_assert!(
                objects.contains(member) || groups.contains(member),
                "{} names a missing member",
                group.id
            );
        }
    }
    for object in scene.objects() {
        if let Some(target) = object.behavior.as_ref().and_then(Behavior::target) {
            prop_assert!(
                objects.contains(&target),
                "{}'s trigger names a missing object",
                object.id
            );
        }
    }
    for (uuid, label) in original.labels() {
        if let Some(now) = scene.uuid_of(label) {
            prop_assert_eq!(now, uuid, "{} names another record", label);
        }
        if let Some(now) = scene.label_of(uuid) {
            prop_assert_eq!(now, label, "{} has another label", uuid);
        }
    }
    Ok(())
}

/// Undo writes the original text back exactly, and redo the applied text.
fn check_undo(folder: &tempfile::TempDir, receipt: &SceneOpsReceipt) -> Result<(), TestCaseError> {
    let path = Path::new(SCENE_FILE);
    let undone =
        crate::scene_edit::restore_scene(folder.path(), path, &receipt.after, &receipt.before);
    prop_assert!(undone.is_ok(), "undo is refused: {:?}", undone.err());
    prop_assert_eq!(
        on_disk(folder),
        receipt.before.clone(),
        "undo restores the exact text"
    );
    let redone =
        crate::scene_edit::restore_scene(folder.path(), path, &receipt.before, &receipt.after);
    prop_assert!(redone.is_ok(), "redo is refused: {:?}", redone.err());
    prop_assert_eq!(
        on_disk(folder),
        receipt.after.clone(),
        "redo restores the applied text"
    );
    Ok(())
}

/// Plan and apply one batch on one scene and check every property.
fn check_batch(spec: &SceneSpec, batch: &Value) -> Result<(), TestCaseError> {
    let ops: Vec<SceneOp> = match serde_json::from_value(batch.clone()) {
        Ok(ops) => ops,
        // A batch the tool's input refuses never reaches the scene.
        Err(error) => {
            prop_assert!(!error.to_string().is_empty());
            return Ok(());
        }
    };
    let scene = spec.text();
    let original = Scene::from_json(&scene).expect("generated scenes load");
    let folder = project(&scene);
    let path = Path::new(SCENE_FILE);
    let planned = plan_scene_ops(folder.path(), path, &scene, &ops);
    prop_assert_eq!(on_disk(&folder), scene.clone(), "a dry run never writes");
    let applied = apply_scene_ops(folder.path(), path, &scene, &ops);
    match (planned, applied) {
        (Ok(plan), Ok(receipt)) => {
            prop_assert!(plan.dangling.is_clear());
            prop_assert_eq!(
                without_minted(&plan.after, &scene),
                without_minted(&receipt.after, &scene),
                "the dry run's text is the written text, up to minted UUIDs"
            );
            prop_assert_eq!(
                (&plan.created, &plan.changed, &plan.deleted, &plan.select),
                (
                    &receipt.created,
                    &receipt.changed,
                    &receipt.deleted,
                    &receipt.select
                )
            );
            prop_assert_eq!(on_disk(&folder), receipt.after.clone());
            check_result(&original, &receipt.after)?;
            check_undo(&folder, &receipt)?;
        }
        (Ok(plan), Err(error)) => {
            prop_assert!(
                !plan.dangling.is_clear()
                    && matches!(error, SceneEditError::DeleteLeavesReferences(_)),
                "the dry run accepted what the apply refused: {}",
                steelgum_platform::error_chain::ErrorChain(&error)
            );
            prop_assert_eq!(on_disk(&folder), scene, "a refused batch writes nothing");
        }
        (Err(error), Ok(_)) => {
            prop_assert!(
                false,
                "the dry run refused what the apply wrote: {}",
                steelgum_platform::error_chain::ErrorChain(&error)
            );
        }
        (Err(planned), Err(applied)) => {
            prop_assert_eq!(
                without_minted(&planned.to_string(), &scene),
                without_minted(&applied.to_string(), &scene),
                "the dry run and the apply refuse alike, up to minted UUIDs"
            );
            prop_assert!(!applied.to_string().is_empty());
            prop_assert_eq!(on_disk(&folder), scene, "a refused batch writes nothing");
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(fuzz::config(256))]

    #[test]
    fn a_batch_applies_soundly_or_is_refused_alike((spec, batch) in scene_and_batch()) {
        check_batch(&spec, &batch)?;
    }
}

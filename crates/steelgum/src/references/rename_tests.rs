use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::Scene;

fn request(kind: IdKind, scene: Option<&str>, from: &str, to: &str) -> RenameRequest {
    RenameRequest {
        kind,
        scene: scene.map(PathBuf::from),
        from: from.into(),
        to: to.into(),
        expected: BTreeMap::new(),
        dry_run: false,
    }
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

#[test]
fn a_dry_run_plans_the_rename_and_the_write_matches_it() {
    let folder = fixture();
    let root = folder.path();
    let mut rename = request(
        IdKind::Object,
        Some("scenes/room.json"),
        "door",
        "front-door",
    );
    rename.dry_run = true;
    let plan = rename_id(root, &rename).unwrap();
    assert!(!plan.written);
    assert_eq!(
        read(root, "scenes/room.json"),
        ROOM,
        "a dry run writes nothing"
    );
    let files: Vec<_> = plan
        .files
        .iter()
        .map(|change| change.file.clone())
        .collect();
    assert_eq!(
        files,
        [
            PathBuf::from("playtests/door.json"),
            "scenes/room.json".into(),
            "steelgum.json".into()
        ]
    );
    assert_eq!(
        plan.untyped.len(),
        3,
        "untyped matches are reported, not changed"
    );

    rename.dry_run = false;
    rename.expected = plan
        .files
        .iter()
        .map(|change| (change.file.clone(), change.sha256_before.clone()))
        .collect();
    let written = rename_id(root, &rename).unwrap();
    assert!(written.written);
    for change in &plan.files {
        let path = change.file.to_str().unwrap();
        assert_eq!(read(root, path), change.after);
    }
    // Only the references changed: the rest of each file keeps its text.
    let room = read(root, "scenes/room.json");
    assert_eq!(room.replace("\"front-door\"", "\"door\""), ROOM);
    let manifest = read(root, "steelgum.json");
    assert_eq!(manifest.replace("\"front-door\"", "\"door\""), MANIFEST);
    assert_eq!(
        read(root, "scenes/yard.json"),
        YARD,
        "the yard's door is another object"
    );
    assert_eq!(read(root, "data/loot.json"), LOOT);
    assert!(read(root, "playtests/door.json").contains(r#""target": "door""#));

    let report = find(root, "front-door");
    assert_eq!(report.definitions.len(), 1);
    assert_eq!(report.references.len(), 5);
}

#[test]
fn renames_structure_keys_arrivals_and_groups() {
    let folder = fixture();
    let root = folder.path();
    let beam = request(IdKind::Object, Some("scenes/room.json"), "beam", "ridge");
    rename_id(root, &beam).unwrap();
    let room = Scene::from_json(&read(root, "scenes/room.json")).unwrap();
    let structure = room.group("shack").unwrap().structure.as_ref().unwrap();
    assert_eq!(structure.densities.get("ridge"), Some(&800.));
    assert!(
        room.group("shack")
            .unwrap()
            .members
            .contains(&"ridge".into())
    );

    let arrive = request(IdKind::Object, Some("scenes/yard.json"), "arrive", "gate");
    let plan = rename_id(root, &arrive).unwrap();
    assert_eq!(plan.files.len(), 2, "the yard and the room's exit");
    assert!(read(root, "scenes/room.json").contains(r#""arrival": "gate""#));

    let group = request(IdKind::Object, Some("scenes/room.json"), "shack", "hut");
    rename_id(root, &group).unwrap();
    let room = Scene::from_json(&read(root, "scenes/room.json")).unwrap();
    assert!(room.group("site").unwrap().members.contains(&"hut".into()));
}

#[test]
fn renames_a_material_everywhere() {
    let folder = fixture();
    let root = folder.path();
    let plan = rename_id(root, &request(IdKind::Material, None, "brick", "clay")).unwrap();
    assert_eq!(plan.files.len(), 2);
    assert!(read(root, "materials.json").contains(r#""id": "clay""#));
    assert!(read(root, "scenes/room.json").contains(r#""material": "clay""#));
}

#[test]
fn refuses_unsafe_renames_without_writing() {
    let folder = fixture();
    let root = folder.path();
    let room = Some("scenes/room.json");
    let error = |rename: RenameRequest| rename_id(root, &rename).unwrap_err().to_string();

    assert!(error(request(IdKind::Object, room, "door", "plate")).contains("already"));
    assert!(error(request(IdKind::Object, room, "door", "Door")).contains("not a stable ID"));
    assert!(error(request(IdKind::Object, room, "nothing", "x")).contains("defines no"));
    assert!(error(request(IdKind::Object, None, "door", "x")).contains("needs the scene"));
    assert!(error(request(IdKind::InputAction, None, "fire", "shoot")).contains("not supported"));

    let mut stale = request(IdKind::Object, room, "door", "front-door");
    stale.expected = [("scenes/room.json".into(), "0".repeat(64))].into();
    assert!(error(stale).contains("changed since it was read"));

    // An editor-only entry covers every scene, so it cannot follow one scene's rename.
    let yard = YARD.replace(r#""id": "door""#, r#""id": "spawn""#);
    std::fs::write(root.join("scenes/yard.json"), yard).unwrap();
    assert!(error(request(IdKind::Object, room, "spawn", "start")).contains("every scene"));

    std::fs::write(root.join("data/loot.json"), "{").unwrap();
    assert!(
        error(request(IdKind::Object, room, "door", "front-door")).contains("could not be loaded")
    );

    assert_eq!(read(root, "scenes/room.json"), ROOM);
    assert_eq!(read(root, "steelgum.json"), MANIFEST);
}

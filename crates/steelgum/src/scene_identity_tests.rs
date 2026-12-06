//! The identity rules of scene version 7: the header, record UUIDs,
//! references by UUID, immutability and the migration from version 6.

use std::path::Path;

use serde_json::{Value, json};

use crate::scene_edit::{SceneEditError, restore_scene};
use crate::scene_fixture::{object, scene as scene_uuid, upgrade};
use crate::{Behavior, Scene, SceneError};

const ROOM: &str = "scenes/room.json";

const LEGACY: &str = r#"{"version": 6, "groups": [
  {"id": "entry", "name": "Entry", "members": ["door", "plate"]}
], "objects": [
  {"id": "door", "center": [0, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true},
  {"id": "plate", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
   "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2}},
  {"id": "exit", "center": [3, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
   "material": "concrete",
   "behavior": {"kind": "enter_scene", "scene": "scenes/yard.json", "arrival": "gate"}}
]}"#;

fn current() -> Value {
    serde_json::from_str(&upgrade(LEGACY, ROOM)).unwrap()
}

fn load(value: &Value) -> Result<Scene, SceneError> {
    Scene::from_json(&value.to_string())
}

#[test]
fn the_migration_gives_derived_uuids_and_stores_references_as_uuids() {
    let scene = load(&current()).unwrap();
    assert_eq!(scene.uuid(), scene_uuid(ROOM));
    let door = scene.object("door").unwrap();
    assert_eq!(door.uuid, object(ROOM, "door"));
    assert_eq!(
        scene.object("plate").unwrap().behavior,
        Some(Behavior::OpenDoorOnEnter {
            target: door.uuid,
            lift: 2.
        })
    );
    assert_eq!(
        scene.object("exit").unwrap().behavior,
        Some(Behavior::EnterScene {
            scene: scene_uuid("scenes/yard.json"),
            arrival: object("scenes/yard.json", "gate"),
        })
    );
    let concrete = crate::identity::Uuid::derive(
        crate::scene_fixture::project(),
        "material",
        None,
        "concrete",
    );
    assert_eq!(scene.object("exit").unwrap().material, Some(concrete));
    assert_eq!(scene.member_labels("entry"), ["door", "plate"]);
    // The same scene at another path gets other UUIDs; the same path the same.
    assert_eq!(upgrade(LEGACY, ROOM), upgrade(LEGACY, ROOM));
    assert_ne!(upgrade(LEGACY, ROOM), upgrade(LEGACY, "scenes/other.json"));
}

#[test]
fn the_migration_refuses_a_reference_to_a_label_the_scene_lacks() {
    let kind = crate::kinds::engine_kind::<crate::SceneDocument>().unwrap();
    let legacy: Value =
        serde_json::from_str(&LEGACY.replace(r#""target": "door""#, r#""target": "ghost""#))
            .unwrap();
    let context = crate::kinds::MigrationContext::in_project(
        Path::new(ROOM),
        crate::scene_fixture::project(),
    );
    let error = kind
        .upgrade(legacy.clone(), &context)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("/objects/1/behavior/target names \"ghost\""),
        "{error}"
    );
    let without_project = crate::kinds::MigrationContext::without_project(Path::new(ROOM));
    assert!(kind.upgrade(legacy, &without_project).is_err());
}

#[test]
fn older_versions_and_missing_headers_name_the_upgrade_command() {
    for legacy in [LEGACY, r#"{"version": 2, "objects": []}"#] {
        let error = Scene::from_json(legacy).unwrap_err();
        assert!(matches!(error, SceneError::Header(_)), "{error}");
        assert!(
            error.to_string().contains(crate::kinds::UPGRADE_COMMAND),
            "{error}"
        );
    }
    let mut newer = current();
    newer["version"] = json!(8);
    assert!(
        load(&newer)
            .unwrap_err()
            .to_string()
            .contains("Update Steelgum")
    );
    let mut wrong = current();
    wrong["kind"] = json!("steelgum.project");
    assert!(matches!(load(&wrong), Err(SceneError::Header(_))));
}

#[test]
fn missing_and_malformed_uuids_are_refused() {
    let mut missing = current();
    missing["objects"][0]
        .as_object_mut()
        .unwrap()
        .remove("uuid");
    assert!(matches!(load(&missing), Err(SceneError::Json(_))));
    let mut no_scene_uuid = current();
    no_scene_uuid.as_object_mut().unwrap().remove("uuid");
    assert!(matches!(load(&no_scene_uuid), Err(SceneError::Json(_))));
    for malformed in [
        "door",
        "00000000-0000-0000-0000-000000000000",
        "01900000-0000-4000-8000-000000000001",
        "01900000-0000-7000-8000-00000000000A",
    ] {
        let mut value = current();
        value["objects"][0]["uuid"] = json!(malformed);
        let error = load(&value).unwrap_err().to_string();
        assert!(error.contains("could not parse"), "{malformed}: {error}");
    }
}

#[test]
fn duplicate_uuids_are_refused_in_drafts_too() {
    let mut value = current();
    value["objects"][1]["uuid"] = value["objects"][0]["uuid"].clone();
    let error = Scene::draft(&value.to_string()).unwrap_err();
    assert!(
        matches!(&error, SceneError::DuplicateUuid { first, second, .. } if first == "door" && second == "plate"),
        "{error}"
    );
    let mut value = current();
    value["groups"][0]["uuid"] = value["uuid"].clone();
    assert!(matches!(
        Scene::draft(&value.to_string()),
        Err(SceneError::DuplicateUuid { .. })
    ));
}

#[test]
fn dangling_references_are_refused() {
    let ghost = object(ROOM, "ghost").to_string();
    let mut member = current();
    member["groups"][0]["members"][0] = json!(ghost);
    assert!(matches!(
        load(&member),
        Err(SceneError::Dangling {
            role: "group member",
            ..
        })
    ));
    let mut target = current();
    target["objects"][1]["behavior"]["target"] = json!(ghost);
    assert!(matches!(
        load(&target),
        Err(SceneError::Dangling {
            role: "trigger target",
            ..
        })
    ));
}

/// Found by the scene operation property tests: a trigger aimed at a group
/// was refused as naming "no object or group in the scene", although the
/// group was there.
#[test]
fn a_trigger_aimed_at_a_group_names_the_group() {
    let mut target = current();
    target["objects"][1]["behavior"]["target"] = target["groups"][0]["uuid"].clone();
    let group = target["groups"][0]["id"].as_str().unwrap().to_owned();
    let error = load(&target).unwrap_err();
    assert!(
        matches!(&error, SceneError::NotAnObject { role: "trigger target", group: named, .. } if *named == group),
        "{error}"
    );
}

#[test]
fn an_edit_never_changes_a_uuid() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("scenes")).unwrap();
    let path = Path::new(ROOM);
    let text = upgrade(LEGACY, ROOM);
    std::fs::write(root.join(path), &text).unwrap();
    let door = object(ROOM, "door").to_string();
    let changed = text.replace(&door, &crate::identity::Uuid::mint().to_string());
    let error = restore_scene(root, path, &text, &changed).unwrap_err();
    assert!(
        matches!(&error, SceneEditError::InvalidScene(SceneError::UuidChanged(label)) if label == "\"door\""),
        "{error}"
    );
    let scene = scene_uuid(ROOM).to_string();
    let moved = text.replace(&scene, &crate::identity::Uuid::mint().to_string());
    assert!(matches!(
        restore_scene(root, path, &text, &moved),
        Err(SceneEditError::InvalidScene(SceneError::UuidChanged(_)))
    ));
    assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), text);
}

#[test]
fn a_copied_scene_is_a_new_set_of_records() {
    let scene = load(&current()).unwrap();
    let copy = scene.copied();
    assert_ne!(copy.uuid(), scene.uuid());
    for original in scene.objects() {
        let copied = copy.object(&original.id).unwrap();
        assert_ne!(copied.uuid, original.uuid);
    }
    let door = copy.object("door").unwrap().uuid;
    assert!(matches!(
        copy.object("plate").unwrap().behavior,
        Some(Behavior::OpenDoorOnEnter { target, .. }) if target == door
    ));
    assert_eq!(copy.member_labels("entry"), ["door", "plate"]);
    // An exit to another scene keeps its destination.
    assert_eq!(
        copy.object("exit").unwrap().behavior,
        scene.object("exit").unwrap().behavior
    );
    Scene::from_json(&copy.to_json().unwrap()).unwrap();
}

use serde_json::json;

use super::super::{edit, plan, read};
use super::IdentityAction;
use crate::identity::Uuid;
use crate::json_patch::PatchOp;
use steelgum_platform::error_chain::ErrorChain;

const MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Test",
  "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
  "runner": null,
  "assets": null,
  "input": {
    "contexts": [{"id": "gameplay", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Gameplay"}],
    "actions": [
      {"id":"fire","uuid":"01900000-0000-7000-8000-0000000000a1","label":"Fire","context":"01900000-0000-7000-8000-0000000000c1","bindings":["MouseLeft"],"mode":"hold"}
    ]
  }
}
"#;

const ROOM: &str = r#"{"version":1,"objects":[{"id":"player-start","center":[0,0.5,0],"size":[1,1,1],"color":[1,1,1],"solid":false}]}"#;

const GAMEPLAY: &str = "01900000-0000-7000-8000-0000000000c1";
const FIRE: &str = "01900000-0000-7000-8000-0000000000a1";

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let room = crate::scene_fixture::upgrade(ROOM, "scenes/room.json");
    for (path, text) in [("steelgum.json", MANIFEST), ("scenes/room.json", &room)] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    folder
}

fn ops(value: serde_json::Value) -> Vec<PatchOp> {
    serde_json::from_value(value).unwrap()
}

/// Plan a manifest patch and return the error text.
fn refused(root: &std::path::Path, patch: serde_json::Value) -> String {
    let sha = read(root, "steelgum.json").unwrap().sha256;
    let error = plan(root, "steelgum.json", Some(&sha), None, &ops(patch)).unwrap_err();
    ErrorChain(&error).to_string()
}

#[test]
fn a_new_record_gets_a_uuid_and_its_reference_labels_resolve() {
    let folder = project();
    let root = folder.path();
    let sha = read(root, "steelgum.json").unwrap().sha256;
    let receipt = edit(
        root,
        "steelgum.json",
        Some(&sha),
        None,
        &ops(json!([
            {"op": "add", "path": "/input/contexts/-",
             "value": {"id": "menu", "label": "Menu", "parent": "gameplay"}},
            {"op": "add", "path": "/input/actions/-",
             "value": {"id": "pause", "label": "Pause", "context": "menu", "bindings": ["Escape"], "mode": "hold"}}
        ])),
    )
    .unwrap();
    let written: serde_json::Value = serde_json::from_str(&receipt.after).unwrap();
    let menu = &written["input"]["contexts"][1];
    let pause = &written["input"]["actions"][1];
    let menu_uuid = Uuid::parse(menu["uuid"].as_str().unwrap()).unwrap();
    assert_eq!(menu["parent"], GAMEPLAY);
    assert_eq!(pause["context"], menu_uuid.to_string());
    // The UUID follows the label in the written text.
    assert!(
        receipt
            .after
            .contains(&format!("{{\"id\": \"menu\", \"uuid\": \"{menu_uuid}\""))
            && receipt.after.contains("\"id\":\"pause\",\"uuid\":"),
        "{}",
        receipt.after
    );
    let actions: Vec<(IdentityAction, &str)> = (receipt.identity.iter())
        .map(|change| (change.action(), change.id()))
        .collect();
    assert_eq!(
        actions,
        [
            (IdentityAction::Minted, "pause"),
            (IdentityAction::Minted, "menu"),
            (IdentityAction::Resolved, "menu"),
            (IdentityAction::Resolved, "gameplay"),
        ]
    );
    assert_eq!(receipt.identity[2].uuid(), menu_uuid);
    let shown = serde_json::to_value(&receipt).unwrap();
    assert_eq!(shown["identity"][1]["pointer"], "/input/contexts/1");
    assert_eq!(shown["identity"][1]["kind"], "input_context");
    assert_eq!(shown["identity"][1]["action"], "minted");
}

#[test]
fn a_reference_takes_a_uuid_and_refuses_an_unknown_label() {
    let folder = project();
    let root = folder.path();
    let sha = read(root, "steelgum.json").unwrap().sha256;
    let by_uuid = plan(
        root,
        "steelgum.json",
        Some(&sha),
        None,
        &ops(json!([{"op": "add", "path": "/input/actions/-",
            "value": {"id": "jump", "label": "Jump", "context": GAMEPLAY, "bindings": ["Space"], "mode": "hold"}}])),
    )
    .unwrap();
    assert_eq!(by_uuid.identity.len(), 1, "only the minted record");
    let unknown = refused(
        root,
        json!([{"op": "add", "path": "/input/actions/-",
            "value": {"id": "jump", "label": "Jump", "context": "swimming", "bindings": ["Space"], "mode": "hold"}}]),
    );
    assert!(
        unknown.contains(
            "/input/actions/1/context: no input context in this document is labelled \"swimming\""
        ),
        "{unknown}"
    );
}

#[test]
fn an_edit_never_changes_a_uuid_kind_or_version() {
    let folder = project();
    let root = folder.path();
    let other = Uuid::mint().to_string();
    let changed = refused(
        root,
        json!([{"op": "replace", "path": "/input/actions/0/uuid", "value": other}]),
    );
    assert!(
        changed.contains(&format!(
            "changes the UUID of \"fire\" from {FIRE} to {other}"
        )),
        "{changed}"
    );
    let removed = refused(
        root,
        json!([{"op": "remove", "path": "/input/actions/0/uuid"}]),
    );
    assert!(
        removed.contains(&format!("Keep \"uuid\": \"{FIRE}\"")),
        "{removed}"
    );
    // Replacing the whole record without its uuid would make a new record.
    let upserted = refused(
        root,
        json!([{"op": "upsert", "path": "/input/actions", "key": "id",
            "value": {"id": "fire", "label": "Fire", "context": "gameplay", "bindings": ["MouseRight"], "mode": "hold"}}]),
    );
    assert!(upserted.contains("named the record"), "{upserted}");
    let brought = refused(
        root,
        json!([{"op": "add", "path": "/input/actions/-",
            "value": {"id": "jump", "uuid": other, "label": "Jump", "context": "gameplay", "bindings": ["Space"], "mode": "hold"}}]),
    );
    assert!(brought.contains("brings its own uuid"), "{brought}");
    let copied = refused(
        root,
        json!([
            {"op": "copy", "from": "/input/actions/0", "path": "/input/actions/-"},
            {"op": "replace", "path": "/input/actions/1/id", "value": "fire-again"}
        ]),
    );
    assert!(copied.contains("A copy is a new record"), "{copied}");
    let version = refused(
        root,
        json!([{"op": "replace", "path": "/version", "value": 3}]),
    );
    assert!(
        version.contains("/version: an edit cannot change \"version\"")
            && version.contains("--upgrade-project"),
        "{version}"
    );
    let kind = refused(root, json!([{"op": "remove", "path": "/kind"}]));
    assert!(kind.contains("cannot change \"kind\""), "{kind}");
    // A label edit keeps the UUID.
    let sha = read(root, "steelgum.json").unwrap().sha256;
    let relabelled = plan(
        root,
        "steelgum.json",
        Some(&sha),
        None,
        &ops(json!([{"op": "replace", "path": "/input/actions/0/id", "value": "shoot"}])),
    )
    .unwrap();
    assert!(relabelled.after.contains(FIRE) && relabelled.identity.is_empty());
}

#[test]
fn a_texture_path_resolves_through_its_sidecar() {
    let folder = project();
    let root = folder.path();
    std::fs::create_dir_all(root.join("textures")).unwrap();
    // The 26 header bytes the material check reads: a 4 by 4 RGB image.
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(4_u32.to_be_bytes());
    png.extend(4_u32.to_be_bytes());
    png.extend([8, 2, 0, 0, 0]);
    std::fs::write(root.join("textures/paint.png"), png).unwrap();
    let material = |texture: &str| {
        ops(json!([{"op": "add", "path": "/materials", "value": [
            {"id": "paint", "name": "Paint", "roughness": 0.5,
             "textures": {"base_color": texture},
             "uv": {"projection": "world_box", "tile_size": 1}}
        ]}]))
    };
    let error = plan(
        root,
        "materials.json",
        None,
        None,
        &material("textures/paint.png"),
    )
    .unwrap_err();
    let error = ErrorChain(&error).to_string();
    assert!(
        error.contains("/materials/0/textures/base_color") && error.contains("--adopt-files"),
        "{error}"
    );
    let identified =
        crate::identity::files::identify(root, std::path::Path::new("textures/paint.png")).unwrap();
    let planned = plan(
        root,
        "materials.json",
        None,
        None,
        &material("textures/paint.png"),
    )
    .unwrap();
    let written: serde_json::Value = serde_json::from_str(&planned.after).unwrap();
    assert_eq!(
        written["materials"][0]["textures"]["base_color"],
        identified.uuid.to_string()
    );
    assert_eq!(planned.identity[1].id(), "textures/paint.png");
}

#[test]
fn the_manifest_keeps_its_project_uuid() {
    let folder = project();
    let message = refused(
        folder.path(),
        json!([{"op": "replace", "path": "/uuid", "value": "01900000-0000-7000-8000-0000000000ff"}]),
    );
    assert!(message.contains("A file's UUID never changes"), "{message}");
}

#[test]
fn manifest_scene_and_object_labels_resolve_to_their_uuids() {
    let folder = project();
    let root = folder.path();
    let sha = read(root, "steelgum.json").unwrap().sha256;
    let start = crate::scene_fixture::object("scenes/room.json", "player-start");
    let room = crate::scene_fixture::scene("scenes/room.json");
    let receipt = edit(
        root,
        "steelgum.json",
        Some(&sha),
        None,
        &ops(json!([
            {"op": "add", "path": "/gameplay_bindings",
             "value": [{"scene": "scenes/room.json", "role": "spawn", "object": "player-start"}]},
            {"op": "add", "path": "/rendering",
             "value": {"environment": {"background": [0, 0, 0], "ambient_brightness": 1,
                "sun_illuminance": 1, "sun_from": [0, 1, 0], "sun_shadows": false},
                "editor_only_objects": ["player-start"]}}
        ])),
    )
    .unwrap();
    let written: serde_json::Value = serde_json::from_str(&receipt.after).unwrap();
    let binding = &written["gameplay_bindings"][0];
    assert_eq!(binding["scene"], room.to_string());
    assert_eq!(binding["object"], start.to_string());
    assert_eq!(
        written["rendering"]["editor_only_objects"],
        json!([start.to_string()])
    );
    let mut resolved: Vec<(&str, Uuid)> = (receipt.identity.iter())
        .filter(|change| change.action() == IdentityAction::Resolved)
        .map(|change| (change.id(), change.uuid()))
        .collect();
    resolved.sort();
    assert_eq!(
        resolved,
        [
            ("player-start", start),
            ("player-start", start),
            ("scenes/room.json", room)
        ]
    );
    let error = refused(
        root,
        json!([{"op": "replace", "path": "/rendering/editor_only_objects/0", "value": "ghost"}]),
    );
    assert!(error.contains("ghost"), "{error}");
}

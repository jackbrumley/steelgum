use serde_json::json;

use super::*;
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
  },
  "game": {"id": "test", "kinds": [{"id": "test.arsenal", "version": 1}, {"id": "test.mission", "version": 1}]},
  "data_documents": [
    {"id": "arsenal", "label": "Arsenal", "path": "data/catalogue.json", "kind": "test.arsenal"},
    {"id": "missions", "label": "Missions", "folder": "missions", "kind": "test.mission"}
  ]
}
"#;

const CATALOGUE: &str = r#"{
  "kind": "test.arsenal",
  "version": 1,
  "weapons": [
    {"id": "m4a1", "name": "M4A1", "cycle_ticks": 4},
    {"id": "ak", "name": "AK", "cycle_ticks": 5}
  ]
}
"#;

const SCHEMA: &str = r#"{
  "title": "Arsenal",
  "description": "The weapons a player can pick.",
  "type": "object",
  "required": ["kind", "version", "weapons"],
  "properties": {
    "kind": {"const": "test.arsenal", "description": "The document kind. Every Steelgum file names its kind."},
    "version": {"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."},
    "weapons": {"type": "array", "items": {
      "type": "object", "required": ["id", "name", "cycle_ticks"], "additionalProperties": false,
      "properties": {"id": {"type": "string"}, "name": {"type": "string"},
                     "cycle_ticks": {"type": "integer", "minimum": 1, "maximum": 60}}
    }}
  }
}"#;

const MISSION_SCHEMA: &str = r#"{
  "title": "Mission",
  "description": "One mission and its enemy.",
  "type": "object",
  "required": ["kind", "version"],
  "properties": {
    "kind": {"const": "test.mission", "description": "The document kind. Every Steelgum file names its kind."},
    "version": {"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."},
    "enemy": {"type": "string"}
  }
}"#;

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let room = crate::scene_fixture::upgrade(ROOM, "scenes/room.json");
    for (path, text) in [
        ("steelgum.json", MANIFEST),
        ("data/catalogue.json", CATALOGUE),
        ("schemas/test.arsenal/v1.json", SCHEMA),
        ("schemas/test.mission/v1.json", MISSION_SCHEMA),
        ("scenes/room.json", &room),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    folder
}

/// The room, authored in version 1.
const ROOM: &str = r#"{"version":1,"objects":[{"id":"player-start","center":[0,0.5,0],"size":[1,1,1],"color":[1,1,1],"solid":false},{"id":"pad","center":[0,0,2],"size":[1,0.1,1],"color":[1,1,1],"solid":false},{"id":"door","center":[0,1,4],"size":[2,2,0.2],"color":[1,1,1],"solid":true}]}"#;

fn ops(value: serde_json::Value) -> Vec<PatchOp> {
    serde_json::from_value(value).unwrap()
}

#[test]
fn patches_a_data_document_and_keeps_its_layout() {
    let folder = project();
    let root = folder.path();
    let read = read(root, "arsenal").unwrap();
    let receipt = edit(
        root,
        "arsenal",
        Some(&read.sha256),
        None,
        &ops(json!([
            {"op": "replace", "path": "/weapons/id=ak/cycle_ticks", "value": 6},
            {"op": "upsert", "path": "/weapons", "key": "id", "value": {"cycle_ticks": 3, "id": "smg", "name": "SMG"}}
        ])),
    )
    .unwrap();
    assert_eq!(
        receipt.after,
        CATALOGUE.replace(
            "\"cycle_ticks\": 5}",
            "\"cycle_ticks\": 6},\n    {\"cycle_ticks\": 3, \"id\": \"smg\", \"name\": \"SMG\"}"
        )
    );
    assert_eq!(
        std::fs::read_to_string(root.join("data/catalogue.json")).unwrap(),
        receipt.after
    );

    let stale = edit(
        root,
        "arsenal",
        Some(&read.sha256),
        None,
        &ops(json!([{"op": "remove", "path": "/weapons/0"}])),
    );
    assert!(
        matches!(stale, Err(DocumentError::Stale { .. })),
        "{stale:?}"
    );
}

#[test]
fn rejects_a_schema_violation_without_writing() {
    let folder = project();
    let root = folder.path();
    let sha = read(root, "arsenal").unwrap().sha256;
    let error = ErrorChain(
        &edit(
            root,
            "arsenal",
            Some(&sha),
            None,
            &ops(json!([
                {"op": "add", "path": "/weapons/0/recoil", "value": 2},
                {"op": "replace", "path": "/weapons/1/cycle_ticks", "value": 0}
            ])),
        )
        .unwrap_err(),
    )
    .to_string();
    assert!(
        error.contains("/weapons/0/recoil: this field is not allowed"),
        "{error}"
    );
    assert!(
        error.contains("/weapons/1/cycle_ticks: 0 is below the minimum 1"),
        "{error}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("data/catalogue.json")).unwrap(),
        CATALOGUE
    );
}

#[test]
fn the_manifest_edit_must_parse_and_keep_input_bindings_unique() {
    let folder = project();
    let root = folder.path();
    let sha = read(root, "steelgum.json").unwrap().sha256;
    let conflict = ErrorChain(&edit(root, "steelgum.json", Some(&sha), None, &ops(json!([
        {"op": "add", "path": "/input/actions/-",
         "value": {"id": "shoot", "label": "Shoot", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["MouseLeft"], "mode": "hold"}}
    ]))).unwrap_err()).to_string();
    assert!(
        conflict.contains("triggers both \"fire\" and \"shoot\""),
        "{conflict}"
    );
    let added = edit(
        root,
        "steelgum.json",
        Some(&sha),
        None,
        &ops(json!([
            {"op": "add", "path": "/input/actions/-",
             "value": {"id": "crouch", "label": "Crouch", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyC"], "mode": "hold"}}
        ])),
    )
    .unwrap();
    // The new action joins the list on its own compact line; the rest is untouched.
    let (head, tail) = added
        .after
        .split_once("\"bindings\":[\"MouseLeft\"],\"mode\":\"hold\"},\n      {")
        .unwrap();
    assert!(MANIFEST.starts_with(head), "{head}");
    let (line, rest) = tail.split_once('\n').unwrap();
    assert!(
        line.contains("\"id\":\"crouch\"") && line.ends_with('}'),
        "{line}"
    );
    assert!(MANIFEST.ends_with(rest), "{rest}");
}

#[test]
fn a_route_names_its_scene_and_objects_by_label() {
    let folder = project();
    let root = folder.path();
    let route = json!({"kind": "steelgum.playtest-route", "version": 2,
                       "scene": "scenes/room.json", "expected_trigger": "pad", "expected_door": "door",
                       "steps": [{"forward": 1, "ticks": 60,
                                  "expect": [{"event": "interacted", "object": "pad", "scene": "scenes/room.json"}]}]});
    let receipt = edit(root, "playtests/walk.json", None, Some(&route), &[]).unwrap();
    let written: serde_json::Value = serde_json::from_str(&receipt.after).unwrap();
    let object = |label: &str| crate::scene_fixture::object("scenes/room.json", label).to_string();
    let scene = crate::scene_fixture::scene("scenes/room.json").to_string();
    assert_eq!(written["scene"], scene);
    assert_eq!(written["expected_trigger"], object("pad"));
    assert_eq!(written["expected_door"], object("door"));
    assert_eq!(written["steps"][0]["expect"][0]["object"], object("pad"));
    assert_eq!(written["steps"][0]["expect"][0]["scene"], scene);
    assert_eq!(receipt.identity.len(), 5, "{:?}", receipt.identity);
    let unknown = plan(
        root,
        "playtests/walk.json",
        Some(&receipt.sha256),
        None,
        &ops(json!([{"op": "replace", "path": "/expected_door", "value": "gate"}])),
    )
    .unwrap_err()
    .to_string();
    assert!(
        unknown.contains("/expected_door") && unknown.contains("gate"),
        "{unknown}"
    );
}

#[test]
fn creates_playtests_that_name_real_objects() {
    let folder = project();
    let root = folder.path();
    let object = |label: &str| crate::scene_fixture::object("scenes/room.json", label);
    let gate = object("gate");
    let route = json!({"kind": "steelgum.playtest-route", "version": 2,
                       "scene": crate::scene_fixture::scene("scenes/room.json"),
                       "expected_trigger": object("pad"), "expected_door": gate,
                       "steps": [{"forward": 1, "strafe": 0, "ticks": 60}]});
    let error = edit(root, "playtests/walk.json", None, Some(&route), &[])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(&format!(
            "names object {gate}, which is not found in any reachable scene (searched scenes/room.json)"
        )),
        "{error}"
    );
    let receipt = edit(
        root,
        "playtests/walk.json",
        None,
        Some(&route),
        &ops(json!([{"op": "replace", "path": "/expected_door", "value": object("door")}])),
    )
    .unwrap();
    assert!(receipt.created);
    assert!(
        receipt
            .after
            .contains("\"steps\": [\n    {\"forward\": 1, \"strafe\": 0, \"ticks\": 60}\n  ]"),
        "{}",
        receipt.after
    );
    let again = edit(root, "playtests/walk.json", None, Some(&route), &[]);
    assert!(
        matches!(again, Err(DocumentError::Exists { .. })),
        "{again:?}"
    );
    let names: Vec<String> = list(root)
        .unwrap()
        .into_iter()
        .map(|listing| listing.document)
        .collect();
    assert_eq!(
        names,
        [
            "steelgum.json",
            "materials.json",
            "arsenal",
            "playtests/walk.json"
        ]
    );
    for bad in [
        "../x.json",
        "playtests/Up.json",
        "scenes/room.json",
        "missions",
    ] {
        assert!(resolve(root, bad).is_err(), "{bad}");
    }
}

#[cfg(unix)]
#[test]
fn runs_the_games_check_on_the_candidate_before_writing() {
    let folder = project();
    let root = folder.path();
    // The check rejects any mission whose file mentions "boss".
    std::fs::write(
        root.join("check.sh"),
        "#!/bin/sh\nif grep -q boss \"$1\"; then echo \"$1: bosses are not ready\"; exit 1; fi\necho ok\n",
    )
    .unwrap();
    let sha = read(root, "steelgum.json").unwrap().sha256;
    edit(
        root,
        "steelgum.json",
        Some(&sha),
        None,
        &ops(json!([
            {"op": "add", "path": "/data_documents/1/check", "value": ["sh", "check.sh", "{file}"]}
        ])),
    )
    .unwrap();
    let mission = |enemy: &str| json!({"kind": "test.mission", "version": 1, "enemy": enemy});
    let error = edit(
        root,
        "missions/first.json",
        None,
        Some(&mission("boss")),
        &[],
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("missions/first.json: bosses are not ready"),
        "{error}"
    );
    assert!(!root.join("missions/first.json").exists());
    let leftovers = std::fs::read_dir(root.join("missions")).unwrap().count();
    assert_eq!(leftovers, 0, "the candidate file is removed");
    let receipt = edit(
        root,
        "missions/first.json",
        None,
        Some(&mission("scout")),
        &[],
    )
    .unwrap();
    assert_eq!(receipt.check_output.as_deref(), Some("ok"));
}

#[test]
fn rejects_bad_declarations() {
    let document =
        |value: serde_json::Value| serde_json::from_value::<DataDocument>(value).unwrap();
    let game: crate::kinds::ProjectGame = serde_json::from_value(
        json!({"id": "test", "kinds": [{"id": "test.arsenal", "version": 1}]}),
    )
    .unwrap();
    for (bad, fragment) in [
        (
            json!({"id": "a", "label": "A", "kind": "test.arsenal"}),
            "exactly one of path or folder",
        ),
        (
            json!({"id": "a", "label": "A", "path": "../a.json", "kind": "test.arsenal"}),
            "inside the project",
        ),
        (
            json!({"id": "a", "label": "A", "path": "a.json", "kind": "test.arsenal", "check": ["true"]}),
            "{file}",
        ),
        (
            json!({"id": "a", "label": "A", "path": "steelgum.json", "kind": "test.arsenal"}),
            "cannot register",
        ),
        (
            json!({"id": "a", "label": "A", "folder": "playtests", "kind": "test.arsenal"}),
            "playtests holds playtest routes",
        ),
        (
            json!({"id": "a", "label": "A", "path": "a.json", "kind": "test.loot"}),
            "names kind \"test.loot\", which game \"test\" does not declare. Add {\"id\": \"test.NAME\", \"version\": 1} to game.kinds",
        ),
        (
            json!({"id": "a", "label": "A", "path": "a.json", "kind": "other.arsenal"}),
            "which game \"test\" does not declare",
        ),
        (
            json!({"id": "a", "label": "A", "path": "a.json", "kind": "steelgum.nothing"}),
            "unknown kind \"steelgum.nothing\". Registered kinds: steelgum.surface-materials",
        ),
        (
            json!({"id": "a", "label": "A", "path": "a.json", "kind": "steelgum.surface-materials"}),
            "lives at materials.json",
        ),
    ] {
        let error = validate_declarations(&[document(bad)], Some(&game)).unwrap_err();
        assert!(error.contains(fragment), "{error}");
    }
    let gameless =
        document(json!({"id": "a", "label": "A", "path": "a.json", "kind": "test.arsenal"}));
    let error = validate_declarations(&[gameless], None).unwrap_err();
    assert!(error.contains("steelgum.json declares no game"), "{error}");
    let schema_only = serde_json::from_value::<DataDocument>(
        json!({"id": "a", "label": "A", "path": "a.json", "schema": "a.schema.json"}),
    );
    assert!(
        schema_only.is_err(),
        "a data document needs a kind, not a schema"
    );
}

#[test]
fn a_game_document_needs_its_header_and_loads_through_its_kind() {
    let folder = project();
    let root = folder.path();
    let loaded = load(root, "arsenal").unwrap();
    assert_eq!(loaded["weapons"][0]["id"], "m4a1");
    let listed = list(root).unwrap();
    let arsenal = listed
        .iter()
        .find(|listing| listing.document == "arsenal")
        .unwrap();
    assert_eq!(arsenal.kind, "test.arsenal");
    assert_eq!(
        registered(root).unwrap(),
        [
            (
                PathBuf::from("materials.json"),
                "steelgum.surface-materials".to_owned()
            ),
            (
                PathBuf::from("data/catalogue.json"),
                "test.arsenal".to_owned()
            )
        ]
    );

    let bare = CATALOGUE.replace("  \"kind\": \"test.arsenal\",\n  \"version\": 1,\n", "");
    std::fs::write(root.join("data/catalogue.json"), bare).unwrap();
    let error = ErrorChain(&load(root, "arsenal").unwrap_err()).to_string();
    assert!(
        error.contains(
            "/kind: needs the header \"kind\": \"test.arsenal\", \"version\": 1 as its first fields"
        ),
        "{error}"
    );
    let problems = schema_problems(root, "arsenal").unwrap().unwrap();
    assert_eq!(problems[0].pointer, "/kind", "{problems:?}");
}

#[test]
fn edits_a_registered_kind_with_its_schema_and_rules() {
    let folder = project();
    let root = folder.path();
    let paint = json!({"id": "paint", "name": "Paint", "roughness": 0.5,
                       "uv": {"projection": "world_box", "tile_size": 1}});
    let add = |material: serde_json::Value| {
        ops(json!([{"op": "add", "path": "/materials", "value": [material]}]))
    };

    // A new document of a kind starts at the kind's version.
    let mut rough = paint.clone();
    rough["roughness"] = json!(3);
    let failure = edit(root, "materials.json", None, None, &add(rough)).unwrap_err();
    // The problems live in the source, so a chain prints them once.
    let error = ErrorChain(&failure).to_string();
    let problem = "/materials/0/roughness: 3 is above the maximum 1";
    assert!(error.contains(problem), "{error}");
    assert_eq!(error.matches("not a valid").count(), 1, "{error}");
    assert!(!root.join("materials.json").exists());

    let planned = plan(root, "materials.json", None, None, &add(paint.clone())).unwrap();
    assert!(!root.join("materials.json").exists(), "a plan never writes");
    assert_eq!(planned.kind.as_deref(), Some("steelgum.surface-materials"));
    assert!(
        planned
            .after
            .starts_with("{\n  \"kind\": \"steelgum.surface-materials\",\n  \"version\": 2,"),
        "{}",
        planned.after
    );
    let receipt = edit(root, "materials.json", None, None, &add(paint)).unwrap();
    // The plan and the edit each mint the new material's UUID.
    let minted = |receipt: &DocumentReceipt| receipt.identity[0].uuid().to_string();
    assert_eq!(
        receipt.after,
        planned.after.replace(&minted(&planned), &minted(&receipt))
    );

    let read = read(root, "materials.json").unwrap();
    assert_eq!(read.kind.as_deref(), Some("steelgum.surface-materials"));
    let renamed =
        ops(json!([{"op": "replace", "path": "/materials/id=paint/name", "value": "Gloss"}]));
    let receipt = plan(root, "materials.json", Some(&read.sha256), None, &renamed).unwrap();
    assert_eq!(
        receipt.changes,
        [ValueChange {
            pointer: "/materials/id=paint/name".into(),
            before: Some(json!("Paint")),
            after: Some(json!("Gloss")),
        }]
    );
    let duplicate = ops(json!([{"op": "copy", "from": "/materials/0", "path": "/materials/-"}]));
    let error = ErrorChain(
        &edit(root, "materials.json", Some(&read.sha256), None, &duplicate).unwrap_err(),
    )
    .to_string();
    assert!(
        error.contains("/materials/1/uuid: \"paint\" has the uuid")
            && error.contains("A copy is a new record"),
        "{error}"
    );
}

#[test]
fn lists_fixed_kinds_and_refuses_declaring_them() {
    let folder = project();
    let root = folder.path();
    let manifest = read(root, "steelgum.json").unwrap();
    let declare = ops(json!([{"op": "add", "path": "/data_documents/-",
        "value": {"id": "looks", "label": "Looks", "path": "looks.json",
                  "kind": "steelgum.surface-materials"}}]));
    let error = edit(
        root,
        "steelgum.json",
        Some(&manifest.sha256),
        None,
        &declare,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("lives at materials.json"), "{error}");
    let listed = list(root).unwrap();
    let materials = listed
        .iter()
        .find(|listing| listing.document == "materials.json")
        .unwrap();
    assert_eq!(materials.kind, "steelgum.surface-materials");
    assert!(!materials.exists);
    assert_eq!(
        registered(root).unwrap()[0],
        (
            PathBuf::from("materials.json"),
            "steelgum.surface-materials".to_owned()
        )
    );
}

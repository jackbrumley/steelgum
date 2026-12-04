use serde_json::json;

use super::*;

const MANIFEST: &str = r#"{
  "version": 1,
  "name": "Test",
  "scene": "scenes/room.json",
  "runner": null,
  "assets": null,
  "input": {
    "contexts": [{"id": "gameplay", "label": "Gameplay"}],
    "actions": [
      {"id":"fire","label":"Fire","context":"gameplay","bindings":["MouseLeft"]}
    ]
  },
  "data_documents": [
    {"id": "arsenal", "label": "Arsenal", "path": "data/catalogue.json", "schema": "data/catalogue.schema.json"},
    {"id": "missions", "label": "Missions", "folder": "missions"}
  ]
}
"#;

const CATALOGUE: &str = r#"{
  "version": 1,
  "weapons": [
    {"id": "m4a1", "name": "M4A1", "cycle_ticks": 4},
    {"id": "ak", "name": "AK", "cycle_ticks": 5}
  ]
}
"#;

const SCHEMA: &str = r#"{
  "type": "object",
  "required": ["version", "weapons"],
  "properties": {
    "version": {"const": 1},
    "weapons": {"type": "array", "items": {
      "type": "object", "required": ["id", "name", "cycle_ticks"], "additionalProperties": false,
      "properties": {"id": {"type": "string"}, "name": {"type": "string"},
                     "cycle_ticks": {"type": "integer", "minimum": 1, "maximum": 60}}
    }}
  }
}"#;

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    for (path, text) in [
        ("steelgum.json", MANIFEST),
        ("data/catalogue.json", CATALOGUE),
        ("data/catalogue.schema.json", SCHEMA),
        (
            "scenes/room.json",
            r#"{"version":1,"objects":[{"id":"player-start","center":[0,0.5,0],"size":[1,1,1],"color":[1,1,1],"solid":false},{"id":"pad","center":[0,0,2],"size":[1,0.1,1],"color":[1,1,1],"solid":false},{"id":"door","center":[0,1,4],"size":[2,2,0.2],"color":[1,1,1],"solid":true}]}"#,
        ),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    folder
}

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
    let error = edit(
        root,
        "arsenal",
        Some(&sha),
        None,
        &ops(json!([
            {"op": "add", "path": "/weapons/0/recoil", "value": 2},
            {"op": "replace", "path": "/weapons/1/cycle_ticks", "value": 0}
        ])),
    )
    .unwrap_err()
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
    let conflict = edit(root, "steelgum.json", Some(&sha), None, &ops(json!([
        {"op": "add", "path": "/input/actions/-",
         "value": {"id": "shoot", "label": "Shoot", "context": "gameplay", "bindings": ["MouseLeft"]}}
    ])))
    .unwrap_err()
    .to_string();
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
             "value": {"id": "crouch", "label": "Crouch", "context": "gameplay", "bindings": ["KeyC"]}}
        ])),
    )
    .unwrap();
    // The new action joins the list on its own compact line; the rest is untouched.
    let (head, tail) = added
        .after
        .split_once("\"bindings\":[\"MouseLeft\"]},\n      {")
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
fn creates_playtests_that_name_real_objects() {
    let folder = project();
    let root = folder.path();
    let route = json!({"scene": "scenes/room.json", "expected_trigger": "pad", "expected_door": "gate",
                       "steps": [{"forward": 1, "strafe": 0, "ticks": 60}]});
    let error = edit(root, "playtests/walk.json", None, Some(&route), &[])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains(
            "names \"gate\", which is not found in any reachable scene (searched scenes/room.json)"
        ),
        "{error}"
    );
    let receipt = edit(
        root,
        "playtests/walk.json",
        None,
        Some(&route),
        &ops(json!([{"op": "replace", "path": "/expected_door", "value": "door"}])),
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
        .map(|(name, _, _)| name)
        .collect();
    assert_eq!(names, ["steelgum.json", "arsenal", "playtests/walk.json"]);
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
    let error = edit(
        root,
        "missions/first.json",
        None,
        Some(&json!({"enemy": "boss"})),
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
        Some(&json!({"enemy": "scout"})),
        &[],
    )
    .unwrap();
    assert_eq!(receipt.check_output.as_deref(), Some("ok"));
}

#[test]
fn rejects_bad_declarations() {
    let document =
        |value: serde_json::Value| serde_json::from_value::<DataDocument>(value).unwrap();
    for (bad, fragment) in [
        (
            json!({"id": "a", "label": "A"}),
            "exactly one of path or folder",
        ),
        (
            json!({"id": "a", "label": "A", "path": "../a.json"}),
            "inside the project",
        ),
        (
            json!({"id": "a", "label": "A", "path": "a.json", "check": ["true"]}),
            "{file}",
        ),
        (
            json!({"id": "a", "label": "A", "path": "steelgum.json"}),
            "cannot register",
        ),
    ] {
        let error = validate_declarations(&[document(bad)]).unwrap_err();
        assert!(error.contains(fragment), "{error}");
    }
}

use std::path::PathBuf;

use serde_json::json;

use super::*;

#[path = "scene_ops_tests/behaviors.rs"]
mod behaviors;
#[path = "scene_ops_tests/blocks.rs"]
mod blocks;
#[path = "scene_ops_tests/deletes.rs"]
mod deletes;

/// Authored in version 2; [`SCENE`] is the same scene at the current version.
const SCENE_V2: &str = r#"{
  "version": 2,
  "groups": [
    {"id":"walls","name":"Walls","members":["north-wall","south-wall"]}
  ],
  "objects": [
    {"id": "ground", "name": "Ground", "center": [0, -0.15, 0], "size": [12, 0.3, 12], "color": [82, 91, 88], "solid": false},
    {"id": "north-wall", "name": "North wall", "center": [0, 1.6, -6], "size": [12.3, 3.2, 0.3], "color": [100, 115, 124], "solid": true},
    {"id": "south-wall", "name": "South wall", "center": [0, 1.6, 6], "size": [12.3, 3.2, 0.3], "color": [100, 115, 124], "solid": true}
  ]
}
"#;

static SCENE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| crate::scene_fixture::upgrade(SCENE_V2, "scenes/room.json"));

/// The scene with more objects, written in version 6 and raised.
fn with_objects(extra: &str) -> String {
    let legacy = SCENE_V2
        .replacen("\n  ]\n}", extra, 1)
        .replace("\"version\": 2", "\"version\": 6");
    assert_ne!(legacy, SCENE_V2);
    crate::scene_fixture::upgrade(&legacy, "scenes/room.json")
}

fn uuid(label: &str) -> String {
    crate::scene_fixture::object("scenes/room.json", label).to_string()
}

const NO_MATERIALS: Lookups<'static> = Lookups(None);

const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
  "rendering":{"environment":{"background":[0,0,0],"ambient_brightness":100,"sun_illuminance":1000,"sun_from":[0,1,0],"sun_shadows":false},"editor_only_objects":["d75fde41-33fc-5e06-8414-0aa8c9efc4b9"]},
  "object_properties":[{"id":"role","label":"Role","kind":"choice","choices":["shack","target"]}]}"#;

fn ops(value: serde_json::Value) -> Vec<SceneOp> {
    serde_json::from_value(value).unwrap()
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("scenes")).unwrap();
    std::fs::write(folder.path().join("scenes/room.json"), &*SCENE).unwrap();
    std::fs::write(folder.path().join("steelgum.json"), MANIFEST).unwrap();
    folder
}

fn apply(
    folder: &tempfile::TempDir,
    value: serde_json::Value,
) -> Result<SceneOpsReceipt, SceneEditError> {
    let current = std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap();
    apply_scene_ops(
        folder.path(),
        Path::new("scenes/room.json"),
        &current,
        &ops(value),
    )
}

#[test]
fn plans_a_batch_without_writing() {
    let folder = project();
    let batch = json!([
        {"op": "set_object", "id": "ground", "center": [0, -0.2, 0]},
        {"op": "set_object", "id": "north-wall", "properties": {"role": "wizard"}}
    ]);
    let error = plan_scene_ops(
        folder.path(),
        Path::new("scenes/room.json"),
        &SCENE,
        &ops(batch),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("wizard"), "{error}");

    let batch = ops(json!([{"op": "delete_object", "id": "north-wall"}]));
    let planned =
        plan_scene_ops(folder.path(), Path::new("scenes/room.json"), &SCENE, &batch).unwrap();
    let on_disk = std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap();
    assert_eq!(on_disk, *SCENE, "a plan never writes");
    assert_eq!(planned.deleted, ["north-wall"]);
    let left: Vec<_> = (planned.dangling.references.iter())
        .map(|reference| (reference.file.clone(), reference.pointer.as_str()))
        .collect();
    assert_eq!(
        left,
        [(
            PathBuf::from("steelgum.json"),
            "/rendering/editor_only_objects/0"
        )],
        "a dry run lists what a delete leaves"
    );
    let refused = apply_scene_ops(folder.path(), Path::new("scenes/room.json"), &SCENE, &batch)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("deleting north-wall")
            && refused.contains("steelgum.json /rendering/editor_only_objects/0"),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
        *SCENE
    );

    forget_editor_only(&folder);
    let planned =
        plan_scene_ops(folder.path(), Path::new("scenes/room.json"), &SCENE, &batch).unwrap();
    assert!(planned.dangling.is_clear(), "{:?}", planned.dangling);
    let applied =
        apply_scene_ops(folder.path(), Path::new("scenes/room.json"), &SCENE, &batch).unwrap();
    assert_eq!(applied.after, planned.after);
}

/// Drop the manifest's editor-only entry for `north-wall`.
fn forget_editor_only(folder: &tempfile::TempDir) {
    let manifest = MANIFEST.replace(
        r#""editor_only_objects":["d75fde41-33fc-5e06-8414-0aa8c9efc4b9"]"#,
        r#""editor_only_objects":[]"#,
    );
    assert_ne!(manifest, MANIFEST);
    std::fs::write(folder.path().join("steelgum.json"), manifest).unwrap();
}

#[test]
fn builds_a_pitched_roof_and_groups_it_with_typed_properties() {
    let folder = project();
    let receipt = apply(
        &folder,
        json!([
            {"op": "create_object", "id": "roof-west", "name": "West roof", "center": [-1, 3, 0],
             "size": [2.4, 0.15, 4], "rotation": [0, 0, 30], "color": [90, 60, 40]},
            {"op": "duplicate_object", "id": "roof-west", "new_id": "roof-east", "name": "East roof",
             "offset": [2, 0, 0]},
            {"op": "set_object", "id": "roof-east", "rotation": [0, 0, -30]},
            {"op": "create_group", "id": "shack", "name": "Shack", "members": ["roof-west", "roof-east"],
             "properties": {"role": "shack"}},
            {"op": "rotate", "ids": ["shack"], "yaw_degrees": 90}
        ]),
    )
    .unwrap();
    assert_eq!(receipt.created, ["roof-east", "roof-west", "shack"]);
    assert!(receipt.changed.is_empty() && receipt.deleted.is_empty());
    assert_eq!(receipt.select.as_deref(), Some("shack"));
    // Untouched objects keep their exact text.
    for line in SCENE.lines().filter(|line| line.contains("\"id\": ")) {
        assert!(receipt.after.contains(line), "{line} in {}", receipt.after);
    }
    let scene = Scene::from_json(&receipt.after).unwrap();
    let east = scene.object("roof-east").unwrap();
    assert_eq!(east.rotation, Some([0., 90., -30.]));
    // Turning the pair about its centre (0, 0) carries x = 1 to z = -1.
    assert!(
        (east.center[2] + 1.).abs() < 1e-5 && east.center[0].abs() < 1e-5,
        "{:?}",
        east.center
    );
    assert_eq!(
        scene.group("shack").unwrap().properties["role"],
        PropertyValue::Text("shack".into())
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
        receipt.after
    );
}

#[test]
fn a_failing_operation_names_itself_and_writes_nothing() {
    let folder = project();
    let error = apply(
        &folder,
        json!([
            {"op": "create_object", "id": "crate", "center": [0, 0.5, 0], "size": [1, 1, 1]},
            {"op": "set_object", "id": "missing", "blocks": []}
        ]),
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        error,
        "operation 1 (set_object): object \"missing\" is missing from the working scene"
    );
    let duplicate = apply(
        &folder,
        json!([{"op": "create_object", "id": "ground", "center": [0, 0, 0], "size": [1, 1, 1]}]),
    )
    .unwrap_err()
    .to_string();
    assert!(
        duplicate.contains("duplicate scene object ID \"ground\""),
        "{duplicate}"
    );
    let undeclared = apply(
        &folder,
        json!([{"op": "set_object", "id": "ground", "properties": {"role": "barn"}}]),
    )
    .unwrap_err()
    .to_string();
    assert!(undeclared.contains("one of shack, target"), "{undeclared}");
    assert_eq!(
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
        *SCENE
    );
}

#[test]
fn rejects_a_stale_revision() {
    let folder = project();
    let error = apply_scene_ops(
        folder.path(),
        Path::new("scenes/room.json"),
        &SCENE.replace("Ground", "Floor"),
        &ops(json!([{"op": "delete_object", "id": "ground"}])),
    )
    .unwrap_err();
    assert!(matches!(error, SceneEditError::Stale), "{error}");
}

#[test]
fn a_dry_run_refuses_a_record_made_again_under_its_label() {
    let folder = project();
    let plan = |batch| {
        plan_scene_ops(
            folder.path(),
            Path::new("scenes/room.json"),
            &SCENE,
            &ops(batch),
        )
    };
    let ground = uuid("ground");
    let remade = plan(json!([
        {"op": "delete_object", "id": "ground"},
        {"op": "create_object", "id": "ground", "center": [0, 0, 0], "size": [1, 1, 1]}
    ]))
    .unwrap_err()
    .to_string();
    assert!(
        remade.starts_with("operation 1 (create_object): \"ground\" named the record ")
            && remade.contains(&ground)
            && remade.contains("set_object"),
        "{remade}"
    );
    // A group emptied and then made again is a new group too.
    let regrouped = plan(json!([
        {"op": "assign", "members": ["north-wall", "south-wall"], "group": null},
        {"op": "create_group", "id": "walls", "name": "Walls", "members": ["north-wall"]}
    ]))
    .unwrap_err()
    .to_string();
    assert!(
        regrouped.starts_with("operation 1 (create_group)"),
        "{regrouped}"
    );
    // Another label is a new record, and a later batch may reuse the old label.
    let renamed = plan(json!([
        {"op": "delete_object", "id": "ground"},
        {"op": "create_object", "id": "floor", "center": [0, 0, 0], "size": [1, 1, 1]}
    ]))
    .unwrap();
    assert_eq!(renamed.created, ["floor"]);
    assert_eq!(renamed.deleted, ["ground"]);
}

/// Found by the scene operation property tests: `1e39` reads as an `f32`
/// infinity, which was written as `null` and then refused as "could not
/// parse scene JSON".
#[test]
fn a_number_beyond_f32_is_refused_as_one() {
    for op in [
        json!({"op": "set_object", "id": "ground", "center": [1e39, 0, 0]}),
        json!({"op": "duplicate_object", "id": "ground", "offset": [0, 1e39, 0]}),
    ] {
        let error = apply_text(&SCENE, &ops(json!([op])), &NO_MATERIALS)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("operation 0") && error.contains("only finite numbers, not inf"),
            "{error}"
        );
    }
}

use serde_json::json;

use super::*;

const SCENE: &str = r#"{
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

const MANIFEST: &str = r#"{"version":1,"name":"Test","scene":"room.json","runner":null,"assets":null,
  "rendering":{"environment":{"background":[0,0,0],"ambient_brightness":100,"sun_illuminance":1000,"sun_from":[0,1,0],"sun_shadows":false},"editor_only_objects":["north-wall"]},
  "object_properties":[{"id":"role","label":"Role","kind":"choice","choices":["shack","target"]}]}"#;

fn ops(value: serde_json::Value) -> Vec<SceneOp> {
    serde_json::from_value(value).unwrap()
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("room.json"), SCENE).unwrap();
    std::fs::write(folder.path().join("steelgum.json"), MANIFEST).unwrap();
    folder
}

fn apply(
    folder: &tempfile::TempDir,
    value: serde_json::Value,
) -> Result<SceneOpsReceipt, SceneEditError> {
    let current = std::fs::read_to_string(folder.path().join("room.json")).unwrap();
    apply_scene_ops(folder.path(), Path::new("room.json"), &current, &ops(value))
}

#[test]
fn plans_a_batch_without_writing() {
    let folder = project();
    let batch = json!([
        {"op": "set_object", "id": "ground", "center": [0, -0.2, 0]},
        {"op": "set_object", "id": "north-wall", "properties": {"role": "wizard"}}
    ]);
    let error = plan_scene_ops(folder.path(), Path::new("room.json"), SCENE, &ops(batch))
        .unwrap_err()
        .to_string();
    assert!(error.contains("wizard"), "{error}");

    let batch = ops(json!([{"op": "delete_object", "id": "north-wall"}]));
    let planned = plan_scene_ops(folder.path(), Path::new("room.json"), SCENE, &batch).unwrap();
    let on_disk = std::fs::read_to_string(folder.path().join("room.json")).unwrap();
    assert_eq!(on_disk, SCENE, "a plan never writes");
    assert_eq!(planned.deleted, ["north-wall"]);
    assert!(
        planned.warnings[0].contains("north-wall"),
        "{:?}",
        planned.warnings
    );
    let applied = apply_scene_ops(folder.path(), Path::new("room.json"), SCENE, &batch).unwrap();
    assert_eq!(applied.after, planned.after);
    assert_eq!(applied.warnings, planned.warnings);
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
    // Untouched objects keep their exact text, and the version rises to 4.
    for line in SCENE.lines().filter(|line| line.contains("\"id\": ")) {
        assert!(receipt.after.contains(line), "{line} in {}", receipt.after);
    }
    assert!(
        receipt.after.starts_with("{\n  \"version\": 4,"),
        "{}",
        receipt.after
    );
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
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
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
            {"op": "set_object", "id": "missing", "solid": false}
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
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
        SCENE
    );
}

#[test]
fn rejects_a_stale_revision() {
    let folder = project();
    let error = apply_scene_ops(
        folder.path(),
        Path::new("room.json"),
        &SCENE.replace("Ground", "Floor"),
        &ops(json!([{"op": "delete_object", "id": "ground"}])),
    )
    .unwrap_err();
    assert!(matches!(error, SceneEditError::Stale), "{error}");
}

#[test]
fn moves_ungroups_and_deletes_groups() {
    let folder = project();
    let moved = apply(
        &folder,
        json!([{"op": "move", "ids": ["walls"], "offset": [0, 0, 1]}]),
    )
    .unwrap();
    assert_eq!(moved.changed, ["north-wall", "south-wall"]);
    assert!(
        moved.after.contains(r#""center": [0, 1.6, -5]"#),
        "{}",
        moved.after
    );

    let copied = apply(
        &folder,
        json!([{"op": "duplicate_group", "group": "walls", "offset": [0, 4, 0], "name": "Upper walls"}]),
    )
    .unwrap();
    let scene = Scene::from_json(&copied.after).unwrap();
    let copy = copied.select.clone().unwrap();
    assert_eq!(scene.group(&copy).unwrap().name, "Upper walls");
    assert_eq!(scene.group_objects(&copy)[0].center, [0., 5.6, -5.]);

    let deleted = apply(&folder, json!([{"op": "delete_group", "group": "walls"}])).unwrap();
    assert_eq!(deleted.deleted, ["north-wall", "south-wall", "walls"]);
    assert_eq!(
        deleted.warnings,
        ["steelgum.json /rendering/editor_only_objects/0 still names deleted \"north-wall\""]
    );
    let ungrouped = apply(&folder, json!([{"op": "ungroup", "group": &copy}])).unwrap();
    assert!(
        Scene::from_json(&ungrouped.after)
            .unwrap()
            .groups()
            .is_empty()
    );
}

#[test]
fn clears_rotation_and_behavior_only_when_asked() {
    let (text, _) = apply_text(
        SCENE,
        &ops(json!([
            {"op": "set_object", "id": "ground", "rotation": [0, 45, 0]},
            {"op": "set_object", "id": "ground", "color": [1, 2, 3]}
        ])),
    )
    .unwrap();
    assert_eq!(
        Scene::from_json(&text)
            .unwrap()
            .object("ground")
            .unwrap()
            .rotation,
        Some([0., 45., 0.])
    );
    let (text, _) = apply_text(
        &text,
        &ops(json!([{"op": "set_object", "id": "ground", "rotation": null}])),
    )
    .unwrap();
    assert_eq!(
        Scene::from_json(&text)
            .unwrap()
            .object("ground")
            .unwrap()
            .rotation,
        None
    );
    assert!(apply_text(SCENE, &[]).is_err());
}

#[test]
fn deletes_leave_no_blank_lines_and_offsets_are_exact() {
    let (text, copy) = apply_text(
        SCENE,
        &ops(json!([
            {"op": "delete_object", "id": "north-wall"},
            {"op": "duplicate_object", "id": "ground", "new_id": "ground-2", "offset": [1.95, 0, 0]},
            {"op": "move", "ids": ["ground-2"], "offset": [-48.975, 0, 0]}
        ])),
    )
    .unwrap();
    assert_eq!(copy.as_deref(), Some("ground-2"));
    assert!(text.contains(r#""center": [-47.025, -0.15, 0]"#), "{text}");
    assert!(!text.contains("\n    \n"), "{text}");
    assert!(text.contains(
        "{\"id\": \"ground\", \"name\": \"Ground\", \"center\": [0, -0.15, 0], \"size\": [12, 0.3, 12], \"color\": [82, 91, 88], \"solid\": false},\n    {\"id\": \"south-wall\""
    ), "{text}");
}

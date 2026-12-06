use std::path::PathBuf;

use serde_json::json;

use super::*;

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
    std::sync::LazyLock::new(|| crate::scene_fixture::upgrade(SCENE_V2, "room.json"));

/// The scene with more objects, written in version 6 and raised.
fn with_objects(extra: &str) -> String {
    let legacy = SCENE_V2
        .replacen("\n  ]\n}", extra, 1)
        .replace("\"version\": 2", "\"version\": 6");
    assert_ne!(legacy, SCENE_V2);
    crate::scene_fixture::upgrade(&legacy, "room.json")
}

fn uuid(label: &str) -> String {
    crate::scene_fixture::object("room.json", label).to_string()
}

const NO_MATERIALS: Lookups<'static> = Lookups(None);

const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"room.json","runner":null,"assets":null,
  "rendering":{"environment":{"background":[0,0,0],"ambient_brightness":100,"sun_illuminance":1000,"sun_from":[0,1,0],"sun_shadows":false},"editor_only_objects":["north-wall"]},
  "object_properties":[{"id":"role","label":"Role","kind":"choice","choices":["shack","target"]}]}"#;

fn ops(value: serde_json::Value) -> Vec<SceneOp> {
    serde_json::from_value(value).unwrap()
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("room.json"), &*SCENE).unwrap();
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
    let error = plan_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &ops(batch))
        .unwrap_err()
        .to_string();
    assert!(error.contains("wizard"), "{error}");

    let batch = ops(json!([{"op": "delete_object", "id": "north-wall"}]));
    let planned = plan_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &batch).unwrap();
    let on_disk = std::fs::read_to_string(folder.path().join("room.json")).unwrap();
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
    let refused = apply_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &batch)
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("deleting north-wall")
            && refused.contains("steelgum.json /rendering/editor_only_objects/0"),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
        *SCENE
    );

    forget_editor_only(&folder);
    let planned = plan_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &batch).unwrap();
    assert!(planned.dangling.is_clear(), "{:?}", planned.dangling);
    let applied = apply_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &batch).unwrap();
    assert_eq!(applied.after, planned.after);
}

/// Drop the manifest's editor-only entry for `north-wall`.
fn forget_editor_only(folder: &tempfile::TempDir) {
    let manifest = MANIFEST.replace(
        r#""editor_only_objects":["north-wall"]"#,
        r#""editor_only_objects":[]"#,
    );
    assert_ne!(manifest, MANIFEST);
    std::fs::write(folder.path().join("steelgum.json"), manifest).unwrap();
}

#[test]
fn a_delete_refuses_to_leave_an_activate_trigger_without_its_mover() {
    let folder = project();
    let scene = with_objects(
        r#",
    {"id": "gate", "center": [0, 1, -2], "size": [2, 2, 0.2], "color": [9, 9, 9], "solid": true,
     "mover": {"kind": "door", "axis": "y", "distance": 2, "speed": 4, "easing": "linear"}},
    {"id": "gate-pad", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "activate", "target": "gate", "on": "enter"}}
  ]
}"#,
    );
    std::fs::write(folder.path().join("room.json"), &scene).unwrap();
    let error = apply(&folder, json!([{"op": "delete_object", "id": "gate"}]))
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("deleting gate leaves gate-pad's trigger target missing"),
        "{error}"
    );
    apply(
        &folder,
        json!([{"op": "delete_object", "id": "gate-pad"}, {"op": "delete_object", "id": "gate"}]),
    )
    .unwrap();
}

#[test]
fn a_refused_delete_names_what_still_needs_the_object() {
    let folder = project();
    let root = folder.path();
    let scene = with_objects(
        r#",
    {"id": "switch-pad", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "open_door_on_enter", "target": "south-wall", "lift": 2}}
  ]
}"#,
    );
    std::fs::write(root.join("room.json"), &scene).unwrap();
    let error = apply(
        &folder,
        json!([{"op": "delete_object", "id": "south-wall"}]),
    )
    .unwrap_err()
    .to_string();
    assert_eq!(
        error,
        "deleting south-wall leaves switch-pad's trigger target missing. Change or delete switch-pad in the same batch"
    );
    let group = apply(&folder, json!([{"op": "delete_group", "group": "walls"}]))
        .unwrap_err()
        .to_string();
    assert!(
        group.contains("deleting south-wall leaves switch-pad's"),
        "{group}"
    );

    // A playtest route names the wall too, so the delete waits for it.
    std::fs::create_dir_all(root.join("playtests")).unwrap();
    std::fs::write(
        root.join("playtests/open.json"),
        crate::scene_fixture::route(
            r#"{"scene": "room.json", "expected_trigger": "switch-pad", "expected_door": "south-wall", "steps": [{"forward": 1, "ticks": 10}]}"#,
            "playtests/open.json",
            &[("room.json", &["switch-pad", "south-wall"])],
        ),
    )
    .unwrap();
    let batch = json!([
        {"op": "delete_object", "id": "switch-pad"},
        {"op": "delete_object", "id": "south-wall"}
    ]);
    let planned =
        plan_scene_ops(root, Path::new("room.json"), &scene, &ops(batch.clone())).unwrap();
    let left: Vec<_> = (planned.dangling.references.iter())
        .map(|reference| (reference.file.clone(), reference.pointer.clone()))
        .collect();
    assert_eq!(
        left,
        [
            (
                PathBuf::from("playtests/open.json"),
                "/expected_door".to_owned()
            ),
            (
                PathBuf::from("playtests/open.json"),
                "/expected_trigger".to_owned()
            ),
        ]
    );
    let refused = apply(&folder, batch.clone()).unwrap_err().to_string();
    assert!(
        refused.contains("playtests/open.json /expected_door"),
        "{refused}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("room.json")).unwrap(),
        scene
    );

    std::fs::remove_file(root.join("playtests/open.json")).unwrap();
    let deleted = apply(&folder, batch).unwrap();
    assert_eq!(deleted.deleted, ["south-wall", "switch-pad"]);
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
        *SCENE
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

    let delete_walls = json!([{"op": "delete_group", "group": "walls"}]);
    let refused = apply(&folder, delete_walls.clone())
        .unwrap_err()
        .to_string();
    assert!(
        refused.contains("steelgum.json /rendering/editor_only_objects/0"),
        "{refused}"
    );
    forget_editor_only(&folder);
    let deleted = apply(&folder, delete_walls).unwrap();
    assert_eq!(deleted.deleted, ["north-wall", "south-wall", "walls"]);
    assert!(deleted.dangling.is_clear());
    let ungrouped = apply(&folder, json!([{"op": "ungroup", "group": &copy}])).unwrap();
    assert!(
        Scene::from_json(&ungrouped.after)
            .unwrap()
            .groups()
            .is_empty()
    );
}

#[test]
fn a_group_left_empty_is_reported_apart_from_named_deletes() {
    let folder = project();
    let plan =
        |batch| plan_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &ops(batch)).unwrap();
    let emptied = plan(json!([
        {"op": "delete_object", "id": "north-wall"},
        {"op": "delete_object", "id": "south-wall"}
    ]));
    assert_eq!(emptied.deleted, ["north-wall", "south-wall", "walls"]);
    assert_eq!(emptied.emptied_groups, ["walls"]);
    assert_eq!(
        emptied.notes(),
        ["group \"walls\" was removed because it became empty"]
    );
    let named = plan(json!([{"op": "delete_group", "group": "walls"}]));
    assert!(named.emptied_groups.is_empty() && named.notes().is_empty());
    let moved_out = plan(json!([
        {"op": "assign", "members": ["north-wall", "south-wall"], "group": null}
    ]));
    assert_eq!(moved_out.emptied_groups, ["walls"]);
}

#[test]
fn a_dry_run_refuses_a_record_made_again_under_its_label() {
    let folder = project();
    let plan = |batch| plan_scene_ops(folder.path(), Path::new("room.json"), &SCENE, &ops(batch));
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

#[test]
fn clears_rotation_and_behavior_only_when_asked() {
    let (text, _) = apply_text(
        &SCENE,
        &ops(json!([
            {"op": "set_object", "id": "ground", "rotation": [0, 45, 0]},
            {"op": "set_object", "id": "ground", "color": [1, 2, 3]}
        ])),
        &NO_MATERIALS,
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
        &NO_MATERIALS,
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
    assert!(apply_text(&SCENE, &[], &NO_MATERIALS).is_err());
}

#[test]
fn deletes_leave_no_blank_lines_and_offsets_are_exact() {
    let (text, copy) = apply_text(
        &SCENE,
        &ops(json!([
            {"op": "delete_object", "id": "north-wall"},
            {"op": "duplicate_object", "id": "ground", "new_id": "ground-2", "offset": [1.95, 0, 0]},
            {"op": "move", "ids": ["ground-2"], "offset": [-48.975, 0, 0]}
        ])),
        &NO_MATERIALS,
    )
    .unwrap();
    assert_eq!(copy.as_deref(), Some("ground-2"));
    assert!(text.contains(r#""center": [-47.025, -0.15, 0]"#), "{text}");
    assert!(!text.contains("\n    \n"), "{text}");
    let ground = SCENE
        .lines()
        .find(|line| line.contains("\"id\": \"ground\""))
        .unwrap();
    let south = SCENE
        .lines()
        .find(|line| line.contains("\"id\": \"south-wall\""))
        .unwrap();
    assert!(text.contains(&format!("{ground}\n{south}")), "{text}");
    let scene = Scene::from_json(&text).unwrap();
    assert_ne!(
        scene.object("ground-2").unwrap().uuid,
        scene.object("ground").unwrap().uuid,
        "a duplicate is a new record"
    );
}

/// The test scene with a pad that lifts `south-wall` as a door, written to disk.
fn door_scene(folder: &tempfile::TempDir) -> String {
    let scene = with_objects(
        r#",
    {"id": "switch-pad", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "open_door_on_enter", "target": "south-wall", "lift": 2}}
  ]
}"#,
    );
    std::fs::write(folder.path().join("room.json"), &scene).unwrap();
    scene
}

fn give_the_door_a_mover() -> serde_json::Value {
    json!({"op": "set_object", "id": "south-wall",
           "mover": {"kind": "door", "axis": "y", "distance": 2, "speed": 4, "easing": "linear"}})
}

fn activate_the_door() -> serde_json::Value {
    json!({"op": "set_object", "id": "switch-pad",
           "behavior": {"kind": "activate", "target": uuid("south-wall"), "on": "enter"}})
}

fn assert_swapped(receipt: &SceneOpsReceipt) {
    let scene = Scene::from_json(&receipt.after).unwrap();
    assert!(scene.object("south-wall").unwrap().mover.is_some());
    assert!(matches!(
        scene.object("switch-pad").unwrap().behavior,
        Some(Behavior::Activate { .. })
    ));
    assert_eq!(receipt.changed, ["south-wall", "switch-pad"]);
}

#[test]
fn swaps_a_door_behavior_for_a_mover_and_trigger_in_one_batch() {
    let folder = project();
    door_scene(&folder);
    let receipt = apply(
        &folder,
        json!([
            {"op": "set_object", "id": "switch-pad", "behavior": null},
            give_the_door_a_mover(),
            activate_the_door()
        ]),
    )
    .unwrap();
    assert_swapped(&receipt);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
        receipt.after
    );
}

#[test]
fn a_batch_may_pass_through_an_invalid_scene_on_the_way() {
    let folder = project();
    let scene = door_scene(&folder);
    // After the first operation the pad lifts a door that has a mover, which
    // no scene allows. The second operation makes the result valid.
    let batch = ops(json!([give_the_door_a_mover(), activate_the_door()]));
    let planned = plan_scene_ops(folder.path(), Path::new("room.json"), &scene, &batch).unwrap();
    assert_swapped(&planned);
    let applied = apply_scene_ops(folder.path(), Path::new("room.json"), &scene, &batch).unwrap();
    assert_eq!(
        applied.after, planned.after,
        "a dry run plans the same write"
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
        applied.after
    );

    // A door's delete may come before the delete of the trigger that names it.
    let deleted = apply(
        &folder,
        json!([
            {"op": "delete_object", "id": "south-wall"},
            {"op": "delete_object", "id": "switch-pad"}
        ]),
    )
    .unwrap();
    assert_eq!(deleted.deleted, ["south-wall", "switch-pad"]);
}

#[test]
fn a_batch_with_an_invalid_final_scene_writes_nothing() {
    let folder = project();
    let scene = door_scene(&folder);
    // The pad still lifts the door, which now also has a mover.
    let batch = ops(json!([give_the_door_a_mover()]));
    let error = plan_scene_ops(folder.path(), Path::new("room.json"), &scene, &batch)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "the scene after the batch is invalid at /objects/3, so nothing was written: trigger \"switch-pad\" needs a different, solid target without a mover and a finite positive lift"
    );
    let refused = apply_scene_ops(folder.path(), Path::new("room.json"), &scene, &batch)
        .unwrap_err()
        .to_string();
    assert_eq!(refused, error);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
        scene
    );

    // Rule problems inside objects carry their own JSON Pointers.
    let error = apply(
        &folder,
        json!([
            {"op": "set_object", "id": "switch-pad", "behavior": null},
            give_the_door_a_mover(),
            {"op": "set_object", "id": "south-wall", "mover": {"kind": "door", "axis": "y", "distance": 2, "speed": -4, "easing": "linear"}}
        ]),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("/objects/2/mover/speed"), "{error}");
    assert_eq!(
        std::fs::read_to_string(folder.path().join("room.json")).unwrap(),
        scene
    );
}

#[test]
fn an_interactable_names_its_input_action_by_label_or_uuid() {
    const USE: &str = "01900000-0000-7000-8000-0000000000a1";
    let folder = project();
    let manifest = MANIFEST.replacen(
        r#""assets":null,"#,
        r#""assets":null,"input":{"contexts":[{"id":"gameplay","uuid":"01900000-0000-7000-8000-0000000000c1","label":"Gameplay"}],
  "actions":[{"id":"use","uuid":"01900000-0000-7000-8000-0000000000a1","label":"Use","context":"01900000-0000-7000-8000-0000000000c1","bindings":["KeyE"]}]},"#,
        1,
    );
    std::fs::write(folder.path().join("steelgum.json"), manifest).unwrap();
    let lever = |action: &str| {
        json!([{"op": "create_object", "id": "lever", "center": [2, 1, 0], "size": [0.2, 0.5, 0.2],
                "interactable": {"action": action, "prompt": "Pull", "radius": 1.5}}])
    };
    let in_project = Lookups(Some(folder.path()));
    for action in ["use", USE] {
        let (text, _) = apply_text(&SCENE, &ops(lever(action)), &in_project).unwrap();
        let scene = Scene::from_json(&text).unwrap();
        let stored = &scene.object("lever").unwrap().interactable;
        assert_eq!(
            stored
                .as_ref()
                .map(|interactable| interactable.action.to_string()),
            Some(USE.to_owned()),
            "{action}"
        );
    }
    let error = apply_text(&SCENE, &ops(lever("jump")), &in_project)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("interactable action \"jump\"") && error.contains("jump"),
        "{error}"
    );
    let outside = apply_text(&SCENE, &ops(lever("use")), &NO_MATERIALS)
        .unwrap_err()
        .to_string();
    assert!(outside.contains("outside a project"), "{outside}");
}

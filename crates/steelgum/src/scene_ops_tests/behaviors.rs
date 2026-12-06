//! Behaviors, movers, triggers and interactables edited by scene
//! operations, alone and in one batch.

use super::*;

/// Found by the scene operation property tests: a group label as a
/// trigger target resolved to the group, and the batch failed later with a
/// message that said the scene had no such record.
#[test]
fn a_trigger_target_names_an_object_not_a_group() {
    let batch = json!([{"op": "set_object", "id": "ground",
        "behavior": {"kind": "open_door_on_enter", "target": "walls", "lift": 2}}]);
    let error = apply_text(&SCENE, &ops(batch), &NO_MATERIALS)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("operation 0") && error.contains("\"walls\" is a group"),
        "{error}"
    );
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

/// The test scene with a pad that lifts `south-wall` as a door, written to disk.
fn door_scene(folder: &tempfile::TempDir) -> String {
    let scene = with_objects(
        r#",
    {"id": "switch-pad", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "open_door_on_enter", "target": "south-wall", "lift": 2}}
  ]
}"#,
    );
    std::fs::write(folder.path().join("scenes/room.json"), &scene).unwrap();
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
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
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
    let planned =
        plan_scene_ops(folder.path(), Path::new("scenes/room.json"), &scene, &batch).unwrap();
    assert_swapped(&planned);
    let applied =
        apply_scene_ops(folder.path(), Path::new("scenes/room.json"), &scene, &batch).unwrap();
    assert_eq!(
        applied.after, planned.after,
        "a dry run plans the same write"
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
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
    let error = plan_scene_ops(folder.path(), Path::new("scenes/room.json"), &scene, &batch)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "the scene after the batch is invalid at /objects/3, so nothing was written: trigger \"switch-pad\" must not block movement, and needs a different target that blocks movement, has no mover and a finite positive lift"
    );
    let refused = apply_scene_ops(folder.path(), Path::new("scenes/room.json"), &scene, &batch)
        .unwrap_err()
        .to_string();
    assert_eq!(refused, error);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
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
        std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap(),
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
  "actions":[{"id":"use","uuid":"01900000-0000-7000-8000-0000000000a1","label":"Use","context":"01900000-0000-7000-8000-0000000000c1","bindings":["KeyE"],"mode":"hold"}]},"#,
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

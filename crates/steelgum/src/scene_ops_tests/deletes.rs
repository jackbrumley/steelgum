//! Deleting objects and groups: what a delete refuses, what it reports and
//! the text it leaves behind.

use super::*;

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
    std::fs::write(folder.path().join("scenes/room.json"), &scene).unwrap();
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
    std::fs::write(root.join("scenes/room.json"), &scene).unwrap();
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
            r#"{"scene": "scenes/room.json", "expected_trigger": "switch-pad", "expected_door": "south-wall", "steps": [{"forward": 1, "ticks": 10}]}"#,
            "playtests/open.json",
            &[("scenes/room.json", &["switch-pad", "south-wall"])],
        ),
    )
    .unwrap();
    let batch = json!([
        {"op": "delete_object", "id": "switch-pad"},
        {"op": "delete_object", "id": "south-wall"}
    ]);
    let planned = plan_scene_ops(
        root,
        Path::new("scenes/room.json"),
        &scene,
        &ops(batch.clone()),
    )
    .unwrap();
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
        std::fs::read_to_string(root.join("scenes/room.json")).unwrap(),
        scene
    );

    std::fs::remove_file(root.join("playtests/open.json")).unwrap();
    let deleted = apply(&folder, batch).unwrap();
    assert_eq!(deleted.deleted, ["south-wall", "switch-pad"]);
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
    let plan = |batch| {
        plan_scene_ops(
            folder.path(),
            Path::new("scenes/room.json"),
            &SCENE,
            &ops(batch),
        )
        .unwrap()
    };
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

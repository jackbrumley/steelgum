use super::*;

static ORIGINAL: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| crate::scene_fixture::upgrade(ORIGINAL_V1, "scenes/room.json"));

/// Authored in version 1; [`ORIGINAL`] is it at the current version.
const ORIGINAL_V1: &str = "{\"version\":1,\"objects\":[\n  {\"id\":\"plate\",\"center\":[0,0,1],\"size\":[2,3,4],\"color\":[3,2,1],\"solid\":false}\n]}\n";

#[test]
fn edits_duplicates_and_restores_objects_without_overwriting_external_changes() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = Path::new("scenes/room.json");
    std::fs::create_dir(root.join("scenes")).unwrap();
    std::fs::write(root.join(path), &*ORIGINAL).unwrap();
    let door = apply_scene_edit(
        root,
        path,
        &ORIGINAL,
        SceneEdit::AddBox {
            target: [3., 0., 0.],
        },
    )
    .unwrap();
    let source = Scene::from_json(&door.after).unwrap();
    let mut properties = ObjectProperties::from(source.object("plate").unwrap());
    properties.color = [20, 170, 64];
    properties.size = [2., 0.2, 2.];
    properties.behavior = Some(Behavior::OpenDoorOnEnter {
        target: source.object(&door.object_id).unwrap().uuid,
        lift: 2.,
    });
    let edited = apply_scene_edit(
        root,
        path,
        &door.after,
        SceneEdit::Properties {
            id: "plate".into(),
            properties: Box::new(properties),
        },
    )
    .unwrap();
    let duplicated = apply_scene_edit(
        root,
        path,
        &edited.after,
        SceneEdit::Duplicate { id: "plate".into() },
    )
    .unwrap();
    assert_eq!(duplicated.object_id, "plate-copy-1");
    let scene = Scene::from_json(&duplicated.after).unwrap();
    assert_eq!(
        scene.object("plate-copy-1").unwrap().behavior,
        scene.object("plate").unwrap().behavior
    );
    assert_ne!(
        scene.object("plate-copy-1").unwrap().uuid,
        scene.object("plate").unwrap().uuid,
        "a duplicate gets its own UUID"
    );
    assert!(delete_object(root, path, &duplicated.after, &door.object_id).is_err());
    restore_scene(root, path, &duplicated.after, &duplicated.before).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join(path)).unwrap(),
        edited.after
    );
    restore_scene(root, path, &duplicated.before, &duplicated.after).unwrap();
    let external = format!("\n{}", duplicated.after);
    std::fs::write(root.join(path), &external).unwrap();
    assert!(matches!(
        restore_scene(root, path, &duplicated.after, &duplicated.before),
        Err(SceneEditError::Stale)
    ));
    assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), external);
}

#[test]
fn typed_properties_must_match_the_declarations() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = Path::new("scenes/room.json");
    std::fs::create_dir(root.join("scenes")).unwrap();
    std::fs::write(root.join(path), &*ORIGINAL).unwrap();
    std::fs::write(
        root.join("steelgum.json"),
        r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
            "object_properties":[{"id":"cover","label":"Cover","kind":"choice","choices":["screen","shield"]}]}"#,
    )
    .unwrap();
    let plate = Scene::from_json(&ORIGINAL).unwrap();
    let mut properties = ObjectProperties::from(plate.object("plate").unwrap());
    properties
        .properties
        .insert("cover".into(), PropertyValue::Text("glass".into()));
    let edit = |properties: ObjectProperties| {
        apply_scene_edit(
            root,
            path,
            &ORIGINAL,
            SceneEdit::Properties {
                id: "plate".into(),
                properties: Box::new(properties),
            },
        )
    };
    let error = edit(properties.clone()).err().unwrap().to_string();
    assert!(error.contains("one of screen, shield"), "{error}");
    assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), *ORIGINAL);

    properties
        .properties
        .insert("cover".into(), PropertyValue::Text("shield".into()));
    let receipt = edit(properties).unwrap();
    let saved = Scene::from_json(&receipt.after).unwrap();
    assert_eq!(
        saved.object("plate").unwrap().properties["cover"],
        PropertyValue::Text("shield".into())
    );
}

#[test]
fn adds_a_box_near_the_target_and_rejects_stale_scene_text() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = Path::new("scene.json");
    std::fs::write(root.join(path), &*ORIGINAL).unwrap();
    let first = add_box(root, path, &ORIGINAL, [6., 0., 2.]).unwrap();
    let edited = std::fs::read_to_string(root.join(path)).unwrap();
    let scene = Scene::from_json(&edited).unwrap();
    assert_eq!(scene.object(&first).unwrap().center, [6., 0.5, 2.]);
    assert!(edited.starts_with(ORIGINAL.trim_end_matches("\n]}\n")));
    assert!(matches!(
        add_box(root, path, &ORIGINAL, [6., 0., 2.]),
        Err(SceneEditError::Stale)
    ));
    let second = add_box(root, path, &edited, [6., 0., 2.]).unwrap();
    let scene = Scene::from_json(&std::fs::read_to_string(root.join(path)).unwrap()).unwrap();
    assert_ne!(first, second);
    assert_ne!(scene.object(&second).unwrap().center, [6., 0.5, 2.]);
    let current = std::fs::read_to_string(root.join(path)).unwrap();
    assert!(matches!(
        delete_object(root, path, &ORIGINAL, &first),
        Err(SceneEditError::Stale)
    ));
    delete_object(root, path, &current, &first).unwrap();
    let current = std::fs::read_to_string(root.join(path)).unwrap();
    let scene = Scene::from_json(&current).unwrap();
    assert!(scene.object(&first).is_none());
    assert!(scene.object(&second).is_some());
    assert!(scene.object("plate").is_some());
}

#[test]
fn changes_only_the_name_and_keeps_the_stable_id() {
    let directory = tempfile::tempdir().unwrap();
    let path = Path::new("scene.json");
    let disk_path = directory.path().join(path);
    fs::write(&disk_path, &*ORIGINAL).unwrap();

    rename_object(directory.path(), path, &ORIGINAL, "plate", "Lever α").unwrap();
    let text = fs::read_to_string(disk_path).unwrap();
    assert_eq!(
        text,
        ORIGINAL.replace("{\"id\"", "{\"name\": \"Lever α\",\"id\"")
    );
    let scene = Scene::from_json(&text).unwrap();
    assert_eq!(scene.object("plate").unwrap().display_name(), "Lever α");
}

#[test]
fn refuses_to_overwrite_an_external_edit() {
    let directory = tempfile::tempdir().unwrap();
    let path = Path::new("scene.json");
    let disk_path = directory.path().join(path);
    let edited = ORIGINAL.replace("[3,2,1]", "[0,2,1]");
    fs::write(&disk_path, &edited).unwrap();

    let result = rename_object(directory.path(), path, &ORIGINAL, "plate", "New name");
    assert!(matches!(result, Err(RenameError::Stale)));
    assert_eq!(fs::read_to_string(disk_path).unwrap(), edited);
}

#[test]
fn replaces_an_explicit_null_without_adding_a_duplicate_key() {
    let text = ORIGINAL.replace("{\"id\"", "{\"name\":null,\"id\"");
    let changed = splice::rename_text(&text, "plate", "A \"quote\"").unwrap();
    let scene = Scene::from_json(&changed).unwrap();
    assert_eq!(scene.object("plate").unwrap().display_name(), "A \"quote\"");
}

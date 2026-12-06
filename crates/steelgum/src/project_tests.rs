use super::test_manifest::{HEADER, derived, upgrade};
use super::*;
use crate::scene_fixture::ROOM;

#[test]
fn creates_multiple_screens_and_preserves_existing_definitions() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let original = format!("{{{HEADER},\"name\":\"Keep this formatting\",\"scene\":\"{ROOM}\"");
    std::fs::write(&path, format!("{original}}}\n")).unwrap();
    let (main, _) = create_screen(root).unwrap();
    let (other, _) = create_screen(root).unwrap();
    assert_eq!(
        (main.id.as_str(), main.buttons[0].label.as_str()),
        ("main-menu", "Play")
    );
    assert_ne!(main.id, other.id);
    assert!(
        std::fs::read_to_string(path)
            .unwrap()
            .starts_with(&original)
    );
    assert_eq!(
        ProjectManifest::discover(root).unwrap().unwrap().screens,
        [main.clone(), other.clone()]
    );
    delete_screen(root, &AuthoredScreen::Custom(main)).unwrap();
    assert_eq!(
        ProjectManifest::discover(root).unwrap().unwrap().screens,
        [other]
    );
}

#[test]
fn pause_menu_edits_validate_and_preserve_other_manifest_text() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let existing = PauseMenuConfig::default();
    let manifest = format!(
        "{{{HEADER}, \"name\":\"Edited by another agent\", \"scene\":\"{ROOM}\", \"pause_menu\":{}}}\n",
        serde_json::to_string(&existing).unwrap(),
    );
    std::fs::write(&path, &manifest).unwrap();
    let mut edited = PauseMenuConfig {
        title: "Break time".into(),
        sensitivity_default: 151,
        ..existing.clone()
    };
    assert!(matches!(
        save_pause_menu(root, &existing, &edited),
        Err(ProjectError::Invalid { .. })
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), manifest);

    edited.sensitivity_default = 35;
    save_pause_menu(root, &existing, &edited).unwrap();
    assert!(std::fs::read_to_string(path).unwrap().starts_with(&format!(
        "{{{HEADER}, \"name\":\"Edited by another agent\", \"scene\":\"{ROOM}\", \"pause_menu\":"
    )));
    let loaded = ProjectManifest::discover(root).unwrap().unwrap();
    assert_eq!(loaded.pause_menu.as_ref(), Some(&edited));
    assert!(matches!(
        save_pause_menu(root, &existing, &existing),
        Err(ProjectError::Stale)
    ));
    assert!(matches!(
        delete_screen(root, &AuthoredScreen::Pause(existing)),
        Err(ProjectError::Stale)
    ));
    delete_screen(root, &AuthoredScreen::Pause(edited)).unwrap();
    assert!(
        ProjectManifest::discover(root)
            .unwrap()
            .unwrap()
            .pause_menu
            .is_none()
    );
}

#[test]
fn discovers_manifest_and_rejects_paths_leaving_the_project() {
    let root = tempfile::tempdir().unwrap();
    let manifest = root.path().join(MANIFEST_FILE);
    assert!(ProjectManifest::discover(root.path()).unwrap().is_none());
    std::fs::write(
        &manifest,
        format!(
            r#"{{{HEADER},
        "name":"Signal Room","scene":"{ROOM}",
        "runner":{{"manifest":"Cargo.toml","binary":"signal-room"}}
    }}"#
        ),
    )
    .unwrap();
    let project = ProjectManifest::discover(root.path()).unwrap().unwrap();
    assert_eq!(project.scene.to_string(), ROOM);
    assert_eq!(project.runner.unwrap().binary, "signal-room");
    std::fs::write(
        &manifest,
        format!(r#"{{{HEADER},"name":"Signal Room","scene":"scenes/room.json"}}"#),
    )
    .unwrap();
    // The starting scene is named by its UUID, not its path.
    assert!(matches!(
        ProjectManifest::discover(root.path()),
        Err(ProjectError::Parse { .. })
    ));
}

#[test]
fn screen_edits_preserve_siblings_validate_actions_and_reject_stale_drafts() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let unrelated = r#"{ "id": "credits", "uuid": "01900000-0000-7000-8000-000000000003", "title": "Credits",
      "buttons": [{"id": "done", "uuid": "01900000-0000-7000-8000-000000000004", "label": "Done"}] }"#;
    let input = format!(
        r#"{{{HEADER},
      "name":"Example","scene":"{ROOM}",
      "screen_actions":[{{"id":"play","label":"Start game"}}],
      "screens":[{{"id":"main-menu","uuid":"01900000-0000-7000-8000-000000000001","title":"Main Menu",
        "buttons":[{{"id":"primary","uuid":"01900000-0000-7000-8000-000000000002","label":"Play"}}]}},{unrelated}]
    }}"#
    );
    std::fs::write(&path, &input).unwrap();
    let original = ProjectManifest::discover(root)
        .unwrap()
        .unwrap()
        .screens
        .remove(0);
    let mut edited = ScreenDefinition {
        title: "Start Screen".into(),
        ..original.clone()
    };
    edited.buttons[0].label = "Begin".into();
    edited.buttons[0].action = Some("missing".into());
    assert!(matches!(
        save_screen(root, &original, &edited),
        Err(ProjectError::Invalid { .. })
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), input);
    edited.buttons[0].action = Some("play".into());
    let moved = ScreenDefinition {
        uuid: crate::identity::Uuid::mint(),
        ..edited.clone()
    };
    assert!(matches!(
        save_screen(root, &original, &moved),
        Err(ProjectError::Invalid { .. })
    ));
    save_screen(root, &original, &edited).unwrap();
    assert!(std::fs::read_to_string(&path).unwrap().contains(unrelated));
    assert!(matches!(
        save_screen(root, &original, &original),
        Err(ProjectError::Stale)
    ));
    assert_eq!(
        ProjectManifest::discover(root).unwrap().unwrap().screens[0],
        edited
    );
}

#[test]
fn changing_display_name_leaves_project_paths_intact() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let input =
        format!(r#"{{ {HEADER}, "name":"Groundsector", "scene":"{ROOM}", "assets":null }}"#);
    std::fs::write(root.join(MANIFEST_FILE), &input).unwrap();
    let manifest = ProjectManifest::discover(root).unwrap().unwrap();
    let mut settings = ProjectSettings::from(&manifest);
    settings.name = "Ground Sector".into();
    let (new_scene, receipt) = save_project_settings(root, &input, &settings).unwrap();
    assert!(new_scene.is_none());
    assert_eq!(
        receipt.after,
        input.replace("Groundsector", "Ground Sector")
    );
}

#[test]
fn screens_validate_ordered_controls_and_transitions() {
    let manifest: serde_json::Value = serde_json::from_str(&upgrade(
        r#"{
        "version": 1,
        "name": "Menu test",
        "scene": "scenes/room.json",
        "screen_actions": [{"id":"play","label":"Play"}],
        "screens": [
            {"id":"main-menu","title":"Main Menu","buttons":[
                {"id":"start","label":"Start","action":"play"},
                {"id":"controls","label":"Controls","target_screen":"controls"}
            ]},
            {"id":"controls","title":"Controls","button_label":"Continue","action":"play"},
            {"id":"game-hud","title":"Game HUD","kind":"hud","hud_labels":[
                {"id":"route","text":"Test route","anchor":"bottom-right"}
            ]}
        ]
    }"#,
    ))
    .unwrap();
    let parse = |document: &serde_json::Value| {
        ProjectManifest::parse(Path::new(MANIFEST_FILE), document.to_string().as_bytes())
    };
    let project = parse(&manifest).unwrap();
    let buttons = &project.screens[0].buttons;
    assert_eq!(buttons[0].action.as_deref(), Some("play"));
    assert_eq!(buttons[1].target_screen, Some(project.screens[1].uuid));
    assert_eq!(project.screens[1].uuid, derived("screen", None, "controls"));
    assert_eq!(project.screens[1].buttons[0].id, "primary");
    assert_eq!(
        project.screens[2].hud_labels[0].anchor,
        HudAnchor::BottomRight
    );

    let mut invalid = manifest.clone();
    let hud = project.screens[2].uuid.to_string();
    invalid["screens"][0]["buttons"][1]["target_screen"] = hud.into();
    assert!(parse(&invalid).is_err());
    let mut invalid = manifest.clone();
    invalid["screens"][0]["buttons"][1]["action"] = "play".into();
    assert!(parse(&invalid).is_err());
    let mut invalid = manifest.clone();
    invalid["screens"][0]["buttons"][1]["id"] = "start".into();
    assert!(parse(&invalid).is_err());
    let mut invalid = manifest;
    invalid["screens"][0]["buttons"][1]["uuid"] = invalid["screens"][1]["uuid"].clone();
    assert!(matches!(
        parse(&invalid),
        Err(ProjectError::DuplicateUuid { .. })
    ));
}

#[test]
fn restores_manifest_snapshots_and_preserves_an_external_edit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let initial = format!("{{{HEADER}, \"name\":\"Example\", \"scene\":\"{ROOM}\"}}\n");
    std::fs::write(&path, &initial).unwrap();
    let (mut screen, create) = create_screen(root).unwrap();
    let original = screen.clone();
    screen.title = "Welcome".into();
    let edit = save_screen(root, &original, &screen).unwrap();
    let delete = delete_screen(root, &AuthoredScreen::Custom(screen.clone())).unwrap();

    let restored = restore_project_manifest(root, &delete.after, &delete.before).unwrap();
    assert_eq!(restored.manifest.screens, [screen]);
    restore_project_manifest(root, &edit.after, &edit.before).unwrap();
    restore_project_manifest(root, &create.after, &create.before).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), initial);
    restore_project_manifest(root, &create.before, &create.after).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), create.after);

    let external = create.after.replace("Example", "External edit");
    std::fs::write(&path, &external).unwrap();
    assert!(matches!(
        restore_project_manifest(root, &create.after, &create.before),
        Err(ProjectError::Stale),
    ));
    assert_eq!(std::fs::read_to_string(path).unwrap(), external);
}

#[test]
fn restores_starting_scene_and_refuses_to_restore_a_missing_room() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let manifest_path = root.join(MANIFEST_FILE);
    let first = crate::scene_fixture::scene("scenes/first.json");
    let original = format!(r#"{{{HEADER},"name":"Example","scene":"{first}"}}"#);
    let original = original.as_str();
    std::fs::write(&manifest_path, original).unwrap();
    std::fs::create_dir(root.join("scenes")).unwrap();
    for name in ["scenes/first.json", "scenes/second.json"] {
        let scene = crate::scene_fixture::upgrade(r#"{"version":1,"objects":[]}"#, name);
        std::fs::write(root.join(name), scene).unwrap();
    }
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .current_dir(root)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Steelgum test",
        "-c",
        "user.email=steelgum@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "Add room fixture",
    ]);

    let changes = ProjectSettings {
        name: "Example".into(),
        scene: crate::scene_fixture::scene("scenes/second.json"),
        assets: None,
    };
    let (starting_scene, receipt) = save_project_settings(root, original, &changes).unwrap();
    assert!(starting_scene.is_some());

    let restored = restore_project_manifest(root, &receipt.after, &receipt.before).unwrap();
    assert_eq!(restored.manifest.scene, first);
    assert!(restored.starting_scene.is_some());
    assert_eq!(std::fs::read_to_string(&manifest_path).unwrap(), original);

    std::fs::remove_file(root.join("scenes/second.json")).unwrap();
    assert!(matches!(
        restore_project_manifest(root, &receipt.before, &receipt.after),
        Err(ProjectError::Scenes(_)),
    ));
    assert_eq!(std::fs::read_to_string(manifest_path).unwrap(), original);
}

#[test]
fn discovers_shared_rendering_and_rejects_duplicate_scene_profiles() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let start = crate::scene_fixture::object("scenes/room.json", "player-start");
    let mut project = serde_json::json!({
        "kind": "steelgum.project",
        "version": 2,
        "uuid": super::test_manifest::UUID,
        "name": "Render fixture",
        "scene": ROOM,
        "rendering": {
            "environment": {
                "background": [111, 143, 162],
                "ambient_brightness": 340.0,
                "sun_illuminance": 7000.0,
                "sun_from": [3.0, 8.0, 5.0],
                "sun_shadows": false
            },
            "editor_only_objects": [start],
            "scenes": [{
                "scene": ROOM,
                "far_clip": 1500.0,
                "editor_camera_start": {
                    "anchor": start, "offset": [0.0, 2.0, 0.0],
                    "yaw_degrees": 0.0, "pitch_degrees": 5.0
                }
            }]
        }
    });
    std::fs::write(&path, project.to_string()).unwrap();

    let manifest = ProjectManifest::discover(root).unwrap().unwrap();
    let rendering = manifest.rendering.unwrap();
    assert_eq!(rendering.environment.background, [111, 143, 162]);
    assert!(rendering.editor_only(start));
    assert_eq!(
        rendering.scene(manifest.scene).unwrap().far_clip,
        Some(1500.)
    );
    let start = rendering
        .scene(manifest.scene)
        .unwrap()
        .editor_camera_start
        .as_ref()
        .unwrap();
    let room = crate::scene_fixture::upgrade(
        r#"{"version":1,"objects":[{"id":"player-start","center":[10,1,5],
            "size":[1,1,1],"color":[0,0,0],"solid":false}]}"#,
        "scenes/room.json",
    );
    let room = crate::Scene::from_json(&room).unwrap();
    assert_eq!(start.position(&room), Some([10., 3., 5.]));
    assert_eq!(start.pitch_degrees, 5.);

    let pitch = &mut project["rendering"]["scenes"][0]["editor_camera_start"]["pitch_degrees"];
    *pitch = serde_json::json!(90.0);
    std::fs::write(&path, project.to_string()).unwrap();
    assert!(matches!(
        ProjectManifest::discover(root),
        Err(ProjectError::Invalid { reason, .. }) if reason.contains("pitch")
    ));
    project["rendering"]["scenes"][0]["editor_camera_start"]["pitch_degrees"] =
        serde_json::json!(5.0);

    let scenes = project["rendering"]["scenes"].as_array_mut().unwrap();
    scenes.push(serde_json::json!({"scene": ROOM}));
    std::fs::write(&path, project.to_string()).unwrap();
    assert!(matches!(
        ProjectManifest::discover(root),
        Err(ProjectError::Invalid {
            reason: "each scene may have one set of rendering settings",
            ..
        })
    ));
}

#[test]
fn model_bindings_need_a_model_format_and_objects_in_their_scene() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let crate_box = crate::scene_fixture::object("scenes/room.json", "crate");
    let lamp = crate::scene_fixture::object("scenes/room.json", "lamp");
    let wall = crate::scene_fixture::object("scenes/room.json", "wall");
    let crate_model = "01900000-0000-7000-8000-0000000000c1";
    let lamp_model = "01900000-0000-7000-8000-0000000000c2";
    let project = serde_json::json!({
        "kind": "steelgum.project",
        "version": 2,
        "uuid": super::test_manifest::UUID,
        "name": "Model fixture",
        "scene": ROOM,
        "rendering": {
            "environment": {
                "background": [0, 0, 0], "ambient_brightness": 1.0,
                "sun_illuminance": 1.0, "sun_from": [0.0, 1.0, 0.0], "sun_shadows": false
            },
            "scenes": [{
                "scene": ROOM,
                "preview_models": [
                    {"asset": crate_model, "objects": [crate_box]},
                    {"asset": lamp_model, "objects": [lamp], "anchor": [0.0, 0.5, 0.0]}
                ]
            }]
        }
    });
    std::fs::write(&path, project.to_string()).unwrap();
    let manifest = ProjectManifest::discover(root).unwrap().unwrap();
    let rendering = manifest.rendering.unwrap();
    let profile = rendering.scene(manifest.scene).unwrap();
    let binding = profile.model_binding(lamp).unwrap();
    assert_eq!(binding.asset.to_string(), lamp_model);
    assert_eq!(binding.offset([1., 2., 1.]), [0., 1., 0.]);
    assert!(profile.model_binding(wall).is_none());

    // The room has the crate but no lamp.
    let room = crate::scene_fixture::upgrade(
        r#"{"version":1,"objects":[{"id":"crate","center":[0,0.5,0],
            "size":[1,1,1],"color":[0,0,0],"solid":true}]}"#,
        "scenes/room.json",
    );
    let room = crate::Scene::from_json(&room).unwrap();
    let reason = profile.check_model_objects(&room).unwrap_err();
    assert!(
        reason.contains(&lamp.to_string()) && reason.contains(lamp_model) && reason.contains(ROOM),
        "{reason}"
    );

    // The file a binding's UUID names decides its format, by extension.
    use crate::rendering::model::ModelFormat;
    assert_eq!(
        ModelFormat::of(Path::new("models/lamp.glb")),
        Ok(ModelFormat::Gltf)
    );
    assert_eq!(
        ModelFormat::of(Path::new("models/crate.preview.json")),
        Ok(ModelFormat::Preview)
    );
    let refused = ModelFormat::of(Path::new("models/lamp.obj")).unwrap_err();
    assert!(refused.contains(".gltf"), "{refused}");
}

#[test]
fn the_project_uuid_must_be_a_canonical_record_uuid() {
    let parse = |uuid: &str| {
        let text = format!(
            r#"{{"kind":"steelgum.project","version":2,"uuid":"{uuid}","name":"Room","scene":"{ROOM}"}}"#
        );
        ProjectManifest::parse(Path::new(MANIFEST_FILE), text.as_bytes())
    };
    let uuid = super::test_manifest::UUID;
    assert_eq!(parse(uuid).unwrap().uuid.to_string(), uuid);
    assert!(parse(&uuid.replace('0', "A")).is_err());
    assert!(parse("00000000-0000-0000-0000-000000000000").is_err());
}

#[test]
fn an_older_manifest_is_refused_with_the_upgrade_command() {
    let older = r#"{"version":1,"uuid":"01900000-0000-7000-8000-000000000000","name":"Room","scene":"scenes/room.json"}"#;
    let error = ProjectManifest::parse(Path::new(MANIFEST_FILE), older.as_bytes()).unwrap_err();
    let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
    assert!(message.contains(crate::kinds::UPGRADE_COMMAND), "{message}");
    let unheaded = format!(
        r#"{{"version":2,"uuid":"{}","name":"Room","scene":"{ROOM}"}}"#,
        super::test_manifest::UUID
    );
    assert!(ProjectManifest::parse(Path::new(MANIFEST_FILE), unheaded.as_bytes()).is_err());
}

#[test]
fn the_migration_needs_the_project_uuid_and_declared_labels() {
    let kind = crate::kinds::engine_kind::<ProjectManifest>().unwrap();
    let context = crate::kinds::MigrationContext::without_project(Path::new(MANIFEST_FILE));
    let upgrade = |text: &str| kind.upgrade(serde_json::from_str(text).unwrap(), &context);
    let error = upgrade(r#"{"version":1,"name":"Room","scene":"scenes/room.json"}"#).unwrap_err();
    assert!(error.to_string().contains("P1"), "{error}");
    let dangling = r#"{"version":1,"uuid":"01900000-0000-7000-8000-000000000000","name":"Room","scene":"scenes/room.json",
        "input":{"contexts":[{"id":"play","label":"Play"}],
        "actions":[{"id":"jump","label":"Jump","context":"swim","bindings":["Space"]}]}}"#;
    let error = upgrade(dangling).unwrap_err();
    assert!(
        error.to_string().contains("/input/actions/0/context"),
        "{error}"
    );
}

#[test]
fn the_migration_refuses_a_binding_requirement_it_cannot_name_as_a_layer() {
    let kind = crate::kinds::engine_kind::<ProjectManifest>().unwrap();
    let context = crate::kinds::MigrationContext::without_project(Path::new(MANIFEST_FILE));
    let glass = r#"{"version":1,"uuid":"01900000-0000-7000-8000-000000000000","name":"Room","scene":"scenes/room.json",
        "gameplay_bindings":[{"scene":"scenes/room.json","role":"pane","object":"pane","requirement":"glass"}]}"#;
    let error = kind
        .upgrade(serde_json::from_str(glass).unwrap(), &context)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("/gameplay_bindings/0/requirement"),
        "{error}"
    );
}

#[test]
fn the_migration_to_version_2_refuses_a_data_document_without_a_kind() {
    let kind = crate::kinds::engine_kind::<ProjectManifest>().unwrap();
    let context = crate::kinds::MigrationContext::without_project(Path::new(MANIFEST_FILE));
    for entry in [
        r#"{"id":"arsenal","label":"Arsenal","path":"arsenal.json"}"#,
        r#"{"id":"arsenal","label":"Arsenal","path":"arsenal.json","schema":"arsenal.schema.json"}"#,
    ] {
        let manifest = format!(
            r#"{{"version":1,"uuid":"01900000-0000-7000-8000-000000000000","name":"Room","scene":"room.json","data_documents":[{entry}]}}"#
        );
        let error = kind
            .step(serde_json::from_str(&manifest).unwrap(), 1, &context)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("/data_documents/0 has no registered kind")
                && error.contains("remove the entry, upgrade, then declare"),
            "{error}"
        );
    }
}

#[test]
fn steelgum_json_is_a_current_manifest() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = ProjectManifest::discover(&root).unwrap().unwrap();
    assert!(
        manifest.input.is_some(),
        "the door game's input lives in steelgum.json"
    );
}

#[test]
fn the_starting_scene_is_found_by_its_uuid_under_the_scene_folder() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::create_dir_all(root.join("scenes/levels")).unwrap();
    let empty = r#"{"version":1,"objects":[]}"#;
    for path in ["scenes/levels/hall.json", "hall.json"] {
        std::fs::write(root.join(path), crate::scene_fixture::upgrade(empty, path)).unwrap();
    }
    let manifest = |scene: crate::identity::Uuid| {
        let text = format!(r#"{{{HEADER},"name":"Room","scene":"{scene}"}}"#);
        ProjectManifest::parse(Path::new(MANIFEST_FILE), text.as_bytes()).unwrap()
    };
    let hall = manifest(crate::scene_fixture::scene("scenes/levels/hall.json"));
    assert_eq!(
        hall.starting_scene(root).unwrap(),
        Path::new("scenes/levels/hall.json")
    );
    // A scene file outside scenes/ is no scene of the project.
    let outside = crate::scene_fixture::scene("hall.json");
    let error = manifest(outside).starting_scene(root).unwrap_err();
    assert!(
        matches!(error, crate::scene_links::LinkError::UnknownStartingScene(uuid) if uuid == outside),
        "{error}"
    );
    assert!(error.to_string().contains(&outside.to_string()), "{error}");
}

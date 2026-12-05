use super::*;
use crate::Scene;

#[test]
fn creates_multiple_screens_and_preserves_existing_definitions() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let original = "{\"version\":1,\"name\":\"Keep this formatting\",\"scene\":\"room.json\"";
    std::fs::write(&path, format!("{original}}}\n")).unwrap();
    let (main, _) = create_screen(root).unwrap();
    let (other, _) = create_screen(root).unwrap();
    assert_eq!(
        (main.id.as_str(), main.button_label.as_str()),
        ("main-menu", "Play")
    );
    assert_ne!(main.id, other.id);
    assert!(std::fs::read_to_string(path).unwrap().starts_with(original));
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
        "{{\"version\":1, \"name\":\"Edited by another agent\", \"scene\":\"room.json\", \"pause_menu\":{}}}\n",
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
    assert!(std::fs::read_to_string(path).unwrap().starts_with(
        "{\"version\":1, \"name\":\"Edited by another agent\", \"scene\":\"room.json\", \"pause_menu\":"
    ));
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
        r#"{
        "version":1,"name":"Signal Room","scene":"scenes/room.json",
        "runner":{"manifest":"Cargo.toml","binary":"signal-room"}
    }"#,
    )
    .unwrap();
    let project = ProjectManifest::discover(root.path()).unwrap().unwrap();
    assert_eq!(project.scene, Path::new("scenes/room.json"));
    assert_eq!(project.runner.unwrap().binary, "signal-room");
    std::fs::write(
        &manifest,
        r#"{"version":1,"name":"Signal Room","scene":"../outside.json"}"#,
    )
    .unwrap();
    assert!(matches!(
        ProjectManifest::discover(root.path()),
        Err(ProjectError::Invalid { .. })
    ));
}

#[test]
fn screen_edits_preserve_siblings_validate_actions_and_reject_stale_drafts() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let unrelated = r#"{ "id": "credits", "title": "Credits", "button_label": "Done" }"#;
    let input = format!(
        r#"{{
      "version":1,"name":"Example","scene":"room.json",
      "screen_actions":[{{"id":"play","label":"Start game"}}],
      "screens":[{{"id":"main-menu","title":"Main Menu","button_label":"Play"}},{unrelated}]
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
        button_label: "Begin".into(),
        action: Some("missing".into()),
        ..original.clone()
    };
    assert!(matches!(
        save_screen(root, &original, &edited),
        Err(ProjectError::Invalid { .. })
    ));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), input);
    edited.action = Some("play".into());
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
        r#"{ "version":1, "name":"Groundsector", "scene":"scenes/ground.json", "assets":null }"#;
    std::fs::write(root.join(MANIFEST_FILE), input).unwrap();
    let manifest = ProjectManifest::discover(root).unwrap().unwrap();
    let mut settings = ProjectSettings::from(&manifest);
    settings.name = "Ground Sector".into();
    let (new_scene, receipt) = save_project_settings(root, input, &settings).unwrap();
    assert!(new_scene.is_none());
    assert_eq!(
        receipt.after,
        input.replace("Groundsector", "Ground Sector")
    );
}

#[test]
fn screens_keep_legacy_buttons_and_validate_ordered_controls_and_transitions() {
    let manifest = serde_json::json!({
        "version": 1,
        "name": "Menu test",
        "scene": "room.json",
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
    });
    let parse = |document: &serde_json::Value| {
        ProjectManifest::parse(Path::new(MANIFEST_FILE), document.to_string().as_bytes())
    };
    let project = parse(&manifest).unwrap();
    let buttons = project.screens[0].menu_buttons();
    assert_eq!(buttons[0].action.as_deref(), Some("play"));
    assert_eq!(buttons[1].target_screen.as_deref(), Some("controls"));
    assert_eq!(project.screens[1].menu_buttons()[0].id, "primary");
    assert_eq!(
        project.screens[2].hud_labels[0].anchor,
        HudAnchor::BottomRight
    );

    let mut invalid = manifest.clone();
    invalid["screens"][0]["buttons"][1]["target_screen"] = "game-hud".into();
    assert!(parse(&invalid).is_err());
    let mut invalid = manifest.clone();
    invalid["screens"][0]["buttons"][1]["action"] = "play".into();
    assert!(parse(&invalid).is_err());
    let mut invalid = manifest;
    invalid["screens"][0]["buttons"][1]["id"] = "start".into();
    assert!(parse(&invalid).is_err());
}

#[test]
fn restores_manifest_snapshots_and_preserves_an_external_edit() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let initial = "{\"version\":1, \"name\":\"Example\", \"scene\":\"room.json\"}\n";
    std::fs::write(&path, initial).unwrap();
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
    let original = r#"{"version":1,"name":"Example","scene":"first.json"}"#;
    std::fs::write(&manifest_path, original).unwrap();
    for name in ["first.json", "second.json"] {
        std::fs::write(root.join(name), r#"{"version":1,"objects":[]}"#).unwrap();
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
        scene: PathBuf::from("second.json"),
        assets: None,
    };
    let (starting_scene, receipt) = save_project_settings(root, original, &changes).unwrap();
    assert!(starting_scene.is_some());

    let restored = restore_project_manifest(root, &receipt.after, &receipt.before).unwrap();
    assert_eq!(restored.manifest.scene, Path::new("first.json"));
    assert!(restored.starting_scene.is_some());
    assert_eq!(std::fs::read_to_string(&manifest_path).unwrap(), original);

    std::fs::remove_file(root.join("second.json")).unwrap();
    assert!(matches!(
        restore_project_manifest(root, &receipt.before, &receipt.after),
        Err(ProjectError::StartingScene(_)),
    ));
    assert_eq!(std::fs::read_to_string(manifest_path).unwrap(), original);
}

#[test]
fn discovers_shared_rendering_and_rejects_duplicate_scene_profiles() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let mut project = serde_json::json!({
        "version": 1,
        "name": "Render fixture",
        "scene": "room.json",
        "rendering": {
            "environment": {
                "background": [111, 143, 162],
                "ambient_brightness": 340.0,
                "sun_illuminance": 7000.0,
                "sun_from": [3.0, 8.0, 5.0],
                "sun_shadows": false
            },
            "editor_only_objects": ["player-start"],
            "scenes": [{
                "scene": "room.json",
                "far_clip": 1500.0,
                "editor_camera_start": {
                    "anchor": "player-start", "offset": [0.0, 2.0, 0.0],
                    "yaw_degrees": 0.0, "pitch_degrees": 5.0
                }
            }]
        }
    });
    std::fs::write(&path, project.to_string()).unwrap();

    let manifest = ProjectManifest::discover(root).unwrap().unwrap();
    let rendering = manifest.rendering.unwrap();
    assert_eq!(rendering.environment.background, [111, 143, 162]);
    assert!(rendering.editor_only("player-start"));
    assert_eq!(
        rendering.scene(&manifest.scene).unwrap().far_clip,
        Some(1500.)
    );
    let start = rendering
        .scene(&manifest.scene)
        .unwrap()
        .editor_camera_start
        .as_ref()
        .unwrap();
    let room = Scene::from_json(
        r#"{"version":1,"objects":[{"id":"player-start","center":[10,1,5],
            "size":[1,1,1],"color":[0,0,0],"solid":false}]}"#,
    )
    .unwrap();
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
    scenes.push(serde_json::json!({"scene": "room.json"}));
    std::fs::write(&path, project.to_string()).unwrap();
    assert!(matches!(
        ProjectManifest::discover(root),
        Err(ProjectError::Invalid {
            reason: "rendering scene paths must be unique",
            ..
        })
    ));
}

#[test]
fn model_bindings_need_a_model_format_and_objects_in_their_scene() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let path = root.join(MANIFEST_FILE);
    let mut project = serde_json::json!({
        "version": 1,
        "name": "Model fixture",
        "scene": "room.json",
        "rendering": {
            "environment": {
                "background": [0, 0, 0], "ambient_brightness": 1.0,
                "sun_illuminance": 1.0, "sun_from": [0.0, 1.0, 0.0], "sun_shadows": false
            },
            "scenes": [{
                "scene": "room.json",
                "preview_models": [
                    {"asset": "models/crate.preview.json", "objects": ["crate"]},
                    {"asset": "models/lamp.glb", "objects": ["lamp"], "anchor": [0.0, 0.5, 0.0]}
                ]
            }]
        }
    });
    std::fs::write(&path, project.to_string()).unwrap();
    let manifest = ProjectManifest::discover(root).unwrap().unwrap();
    let rendering = manifest.rendering.unwrap();
    let profile = rendering.scene(&manifest.scene).unwrap();
    let lamp = profile.model_binding("lamp").unwrap();
    assert_eq!(lamp.asset, std::path::Path::new("models/lamp.glb"));
    assert_eq!(lamp.offset([1., 2., 1.]), [0., 1., 0.]);
    assert!(profile.model_binding("wall").is_none());

    let room = Scene::from_json(
        r#"{"version":1,"objects":[{"id":"crate","center":[0,0.5,0],
            "size":[1,1,1],"color":[0,0,0],"solid":true}]}"#,
    )
    .unwrap();
    let reason = profile.check_model_objects(&room).unwrap_err();
    assert!(
        reason.contains("lamp")
            && reason.contains("models/lamp.glb")
            && reason.contains("room.json"),
        "{reason}"
    );

    project["rendering"]["scenes"][0]["preview_models"][1]["asset"] =
        serde_json::json!("models/lamp.obj");
    std::fs::write(&path, project.to_string()).unwrap();
    assert!(matches!(
        ProjectManifest::discover(root),
        Err(ProjectError::Invalid { reason, .. }) if reason.contains(".gltf")
    ));
}

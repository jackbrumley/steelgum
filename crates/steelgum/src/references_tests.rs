use std::collections::BTreeSet;
use std::path::Path;

use super::*;

/// The manifest, with `@room` for the room scene's UUID, `@LABEL` for the
/// UUID of the room's object LABEL and `@preview` for the preview model's;
/// [`manifest`] fills them in.
const MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Fixture",
  "scene": "@room",
  "runner": null,
  "assets": null,
  "object_properties": [{"id": "cover", "label": "Cover", "kind": "flag"}],
  "game_settings": [{"id": "walk-speed", "label": "Walk", "unit": "m/s", "min": 1, "max": 5, "default": 2}],
  "gameplay_bindings": [
    {"scene": "@room", "role": "exit-door", "object": "@door", "requirement": {"blocks": "movement"}}
  ],
  "screen_actions": [{"id": "play", "label": "Play"}],
  "screens": [
    {"id": "main-menu", "uuid": "01900000-0000-7000-8000-000000000051", "title": "Main Menu", "buttons": [
      {"id": "start", "uuid": "01900000-0000-7000-8000-0000000000b1", "label": "Start", "action": "play"},
      {"id": "more", "uuid": "01900000-0000-7000-8000-0000000000b2", "label": "More", "target_screen": "01900000-0000-7000-8000-000000000052"}
    ]},
    {"id": "options", "uuid": "01900000-0000-7000-8000-000000000052", "title": "Options", "buttons": [
      {"id": "primary", "uuid": "01900000-0000-7000-8000-0000000000b3", "label": "Go", "action": "play"}
    ]},
    {"id": "hud", "uuid": "01900000-0000-7000-8000-000000000053", "title": "HUD", "kind": "hud", "hud_labels": [
      {"id": "ammo", "uuid": "01900000-0000-7000-8000-0000000000a9", "text": "Ammo", "binding": {"key": "ammo-count", "sample": 30}}
    ]}
  ],
  "input": {
    "contexts": [{"id": "menu", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Menu"},
      {"id": "on-foot", "uuid": "01900000-0000-7000-8000-0000000000c2", "label": "On foot", "parent": "01900000-0000-7000-8000-0000000000c1"}],
    "actions": [{"id": "fire", "uuid": "01900000-0000-7000-8000-0000000000a1", "label": "Fire", "context": "01900000-0000-7000-8000-0000000000c2", "bindings": ["MouseLeft"], "mode": "hold"}]
  },
  "rendering": {
    "environment": {"background": [1, 2, 3], "ambient_brightness": 100, "sun_illuminance": 1000, "sun_from": [1, 2, 3], "sun_shadows": false},
    "editor_only_objects": ["@spawn"],
    "scenes": [{
      "scene": "@room",
      "enclosure_grid": {"spacing": 1, "west": "@wall-w", "east": "@wall-e", "north": "@wall-n", "south": "@wall-s", "floor": "@floor", "ceiling": "@ceiling", "origin": "@spawn"},
      "editor_camera_start": {"anchor": "@spawn", "offset": [0, 1, 0], "yaw_degrees": 0, "pitch_degrees": 0},
      "preview_models": [{"asset": "@preview", "objects": ["@door"]}]
    }]
  },
  "game": {"id": "test", "kinds": [{"id": "test.loot", "version": 1}]},
  "data_documents": [{"id": "loot", "label": "Loot", "path": "data/loot.json", "kind": "test.loot"}]
}
"#;

/// The UUID the preview model file `assets/door.preview.json` stores.
pub(super) const PREVIEW: &str = "01900000-0000-7000-8000-0000000000e1";

/// [`MANIFEST`] with every placeholder replaced by its UUID.
pub(super) fn manifest() -> String {
    let mut text = MANIFEST.replace("\"@room\"", &format!("\"{}\"", crate::scene_fixture::ROOM));
    text = text.replace("\"@preview\"", &format!("\"{PREVIEW}\""));
    let labels = [
        "door", "spawn", "wall-w", "wall-e", "wall-n", "wall-s", "floor", "ceiling",
    ];
    for label in labels {
        let uuid = crate::scene_fixture::object("scenes/room.json", label);
        text = text.replace(&format!("\"@{label}\""), &format!("\"{uuid}\""));
    }
    assert!(!text.contains('@'), "every placeholder is filled");
    text
}

/// A preview model file with the UUID [`PREVIEW`].
fn preview_model() -> String {
    format!(
        r#"{{"kind":"steelgum.preview-model","version":2,"uuid":"{PREVIEW}","parts":[{{"positions":[[0,0,0],[1,0,0],[0,1,0]],"normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],"indices":[0,1,2],"roughness":0.5}}]}}"#
    )
}

const ROOM: &str = r#"{
  "version": 5,
  "groups": [
    {"id": "shack", "name": "Shack", "members": ["post-a", "post-b", "beam"],
     "structure": {"density": 600, "glue": 5000, "densities": {"beam": 800}, "bonds": [{"between": ["floor", "post-a"], "glue": 9000}]}},
    {"id": "doorway", "name": "Doorway", "members": ["door", "plate"], "properties": {"cover": false}},
    {"id": "site", "name": "Site", "members": ["shack", "doorway"]}
  ],
  "objects": [
    {"id": "floor", "center": [0, -0.5, 0], "size": [20, 1, 20], "color": [9, 9, 9], "solid": true},
    {"id": "post-a", "center": [-1, 1, 0], "size": [0.2, 2, 0.2], "color": [9, 9, 9], "solid": true},
    {"id": "post-b", "center": [1, 1, 0], "size": [0.2, 2, 0.2], "color": [9, 9, 9], "solid": true},
    {"id": "beam", "center": [0, 2.1, 0], "size": [2.2, 0.2, 0.2], "color": [9, 9, 9], "solid": true},
    {"id": "door", "center": [5, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true, "material": "brick", "properties": {"cover": true}},
    {"id": "plate", "center": [5, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2}},
    {"id": "exit", "center": [-5, 1, 0], "size": [1, 2, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "enter_scene", "scene": "scenes/yard.json", "arrival": "arrive"}},
    {"id": "spawn", "center": [0, 0.5, 5], "size": [1, 1, 1], "color": [9, 9, 9], "solid": false},
    {"id": "wall-w", "center": [-10, 2, 0], "size": [1, 4, 20], "color": [9, 9, 9], "solid": true},
    {"id": "wall-e", "center": [10, 2, 0], "size": [1, 4, 20], "color": [9, 9, 9], "solid": true},
    {"id": "wall-n", "center": [0, 2, -10], "size": [20, 4, 1], "color": [9, 9, 9], "solid": true},
    {"id": "wall-s", "center": [0, 2, 10], "size": [20, 4, 1], "color": [9, 9, 9], "solid": true},
    {"id": "ceiling", "center": [0, 4.5, 0], "size": [20, 1, 20], "color": [9, 9, 9], "solid": true}
  ]
}
"#;

const YARD: &str = r#"{"version": 1, "objects": [
  {"id": "arrive", "center": [0, 0.5, 0], "size": [1, 1, 1], "color": [9, 9, 9], "solid": false}
]}
"#;

/// A scene no route or exit reaches, with its own `door`.
const SHED: &str = r#"{"version": 1, "objects": [
  {"id": "door", "center": [3, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true}
]}
"#;

/// The library, with the material UUID the scene migration derives from
/// the label `brick`, as the project upgrade gives both.
fn materials() -> String {
    let brick =
        crate::identity::Uuid::derive(crate::scene_fixture::project(), "material", None, "brick");
    format!(
        r#"{{"kind": "steelgum.surface-materials", "version": 2, "materials": [
  {{"id": "brick", "uuid": "{brick}", "name": "Brick", "roughness": 0.5,
   "textures": {{"base_color": "01a2421a-2bcd-7f3c-b60b-49c1773f6c72"}},
   "uv": {{"projection": "world_box", "tile_size": 1}}}}
]}}
"#
    )
}

/// A scene fixture written in an older version, raised to the current one.
fn scene(path: &str) -> String {
    let legacy = match path {
        "scenes/room.json" => ROOM,
        "scenes/yard.json" => YARD,
        "scenes/shed.json" => SHED,
        _ => panic!("no fixture scene {path}"),
    };
    crate::scene_fixture::upgrade(legacy, path)
}

const BRICK_SIDECAR: &str = r#"{"kind": "steelgum.file-identity", "version": 1,
  "uuid": "01a2421a-2bcd-7f3c-b60b-49c1773f6c72"}
"#;

const ROUTE: &str = r#"{"scene": "scenes/room.json", "expected_trigger": "plate", "expected_door": "door",
  "steps": [{"action": "fire", "target": "door"}]}
"#;

const LOOT: &str = r#"{"crates": {"door": {"spawn_in": "door", "count": 2}}}
"#;

/// A version 1 route fixture raised to the current version, its objects
/// looked up in the fixture scenes.
pub(super) fn route(text: &str, path: &str) -> String {
    crate::scene_fixture::route_among(
        text,
        path,
        &[
            ("scenes/room.json", ROOM),
            ("scenes/yard.json", YARD),
            ("scenes/shed.json", SHED),
        ],
    )
}

fn fixture() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    for (path, text) in [
        ("steelgum.json", manifest()),
        ("scenes/room.json", scene("scenes/room.json")),
        ("scenes/yard.json", scene("scenes/yard.json")),
        ("scenes/shed.json", scene("scenes/shed.json")),
        ("materials.json", materials()),
        ("textures/brick.png", "not really a PNG".to_owned()),
        ("textures/brick.png.uid", BRICK_SIDECAR.to_owned()),
        ("playtests/door.json", route(ROUTE, "playtests/door.json")),
        ("data/loot.json", LOOT.to_owned()),
        ("assets/door.preview.json", preview_model()),
        (
            "scenes/notes/readme.json",
            r#"{"note": "not a scene"}"#.to_owned(),
        ),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

fn find(root: &Path, id: &str) -> ReferenceReport {
    let query = Query {
        id: id.into(),
        ..Query::default()
    };
    let report = find_references(root, &query).unwrap();
    assert_eq!(report.problems, [], "the fixture loads cleanly");
    report
}

/// `(file, pointer, kind)` for every reference in a list.
fn places(references: &[Reference]) -> BTreeSet<(String, String, RefKind)> {
    references
        .iter()
        .map(|reference| {
            let file = reference.file.to_string_lossy().replace('\\', "/");
            (file, reference.pointer.clone(), reference.kind)
        })
        .collect()
}

fn set(items: &[(&str, &str, RefKind)]) -> BTreeSet<(String, String, RefKind)> {
    items
        .iter()
        .map(|(file, pointer, kind)| (file.to_string(), pointer.to_string(), *kind))
        .collect()
}

#[test]
fn finds_scene_references_and_definitions_in_every_scene() {
    let folder = fixture();
    let report = find(folder.path(), "door");
    assert_eq!(
        places(&report.definitions),
        set(&[
            (
                "scenes/room.json",
                "/objects/4/id",
                RefKind::ObjectDefinition
            ),
            (
                "scenes/shed.json",
                "/objects/0/id",
                RefKind::ObjectDefinition
            ),
        ])
    );
    assert_eq!(
        places(&report.references),
        set(&[
            (
                "scenes/room.json",
                "/groups/1/members/0",
                RefKind::GroupMember
            ),
            (
                "scenes/room.json",
                "/objects/5/behavior/target",
                RefKind::TriggerTarget
            ),
            (
                "steelgum.json",
                "/gameplay_bindings/0/object",
                RefKind::GameplayBindingObject
            ),
            (
                "steelgum.json",
                "/rendering/scenes/0/preview_models/0/objects/0",
                RefKind::PreviewModelObject
            ),
            (
                "playtests/door.json",
                "/expected_door",
                RefKind::PlaytestObject
            ),
        ])
    );
    let room = Path::new("scenes/room.json").to_owned();
    assert!(
        report
            .references
            .iter()
            .all(|reference| reference.scenes.contains(&room))
    );
    let route = report.references.first().unwrap();
    assert_eq!(
        route.scenes,
        [room, "scenes/yard.json".into()],
        "a route's objects belong to every scene it reaches"
    );
    assert_eq!(
        places(&report.untyped),
        set(&[
            ("playtests/door.json", "/steps/0/target", RefKind::DataValue),
            ("data/loot.json", "/crates/door", RefKind::DataKey),
            (
                "data/loot.json",
                "/crates/door/spawn_in",
                RefKind::DataValue
            ),
        ])
    );
    assert!(report.searched.scenes.contains(&"scenes/yard.json".into()));
    let holders: Vec<_> = report
        .references
        .iter()
        .map(|reference| reference.holder.as_deref())
        .collect();
    assert_eq!(
        holders,
        [None, Some("doorway"), Some("plate"), None, None],
        "scene references name the object or group that holds them"
    );

    let shed_only = Query {
        id: "door".into(),
        kind: Some(IdKind::Object),
        scene: Some("scenes/shed.json".into()),
        verbose: false,
    };
    let report = find_references(folder.path(), &shed_only).unwrap();
    assert_eq!(report.definitions.len(), 1);
    assert_eq!(report.references, []);
}

#[test]
fn finds_each_scene_reference_kind() {
    let folder = fixture();
    let root = folder.path();
    let kinds = |id: &str| -> BTreeSet<RefKind> {
        let report = find(root, id);
        report
            .definitions
            .iter()
            .chain(&report.references)
            .map(|reference| reference.kind)
            .collect()
    };
    use RefKind::*;
    assert_eq!(
        kinds("beam"),
        [ObjectDefinition, GroupMember, StructureDensity].into()
    );
    assert_eq!(
        kinds("floor"),
        [ObjectDefinition, StructureBond, EnclosureGridObject].into()
    );
    assert_eq!(kinds("shack"), [GroupDefinition, GroupMember].into());
    assert_eq!(kinds("arrive"), [ObjectDefinition, ExitArrival].into());
    assert_eq!(
        kinds("brick"),
        [MaterialDefinition, MaterialAssignment].into()
    );
    assert_eq!(
        kinds("cover"),
        [ObjectPropertyDefinition, PropertyValue].into()
    );
    assert_eq!(kinds("scenes/yard.json"), [SceneFile, ExitScene].into());
    assert_eq!(
        kinds("scenes/room.json"),
        [
            SceneFile,
            StartingScene,
            GameplayBindingScene,
            RenderingScene,
            PlaytestScene
        ]
        .into()
    );
    assert_eq!(
        kinds("plate"),
        [ObjectDefinition, GroupMember, PlaytestObject].into()
    );

    let arrival = find(root, "arrive");
    let exit = arrival.references.first().unwrap();
    assert_eq!(exit.file, Path::new("scenes/room.json"));
    assert_eq!(exit.scenes, [Path::new("scenes/yard.json")]);
    let density = find(root, "beam");
    assert!(density.references.iter().any(|reference| reference.key));
}

#[test]
fn finds_each_manifest_and_library_reference_kind() {
    let folder = fixture();
    let root = folder.path();
    let kinds = |id: &str| -> BTreeSet<RefKind> {
        let report = find(root, id);
        report
            .definitions
            .iter()
            .chain(&report.references)
            .map(|reference| reference.kind)
            .collect()
    };
    use RefKind::*;
    assert_eq!(
        kinds("spawn"),
        [
            ObjectDefinition,
            EditorOnlyObject,
            EnclosureGridObject,
            CameraAnchor
        ]
        .into()
    );
    // A preview model file defines itself with the UUID it stores, and
    // the manifest names it by that UUID.
    assert_eq!(
        kinds("assets/door.preview.json"),
        [PreviewModelFile, PreviewModelAsset].into()
    );
    assert_eq!(kinds(PREVIEW), [PreviewModelFile, PreviewModelAsset].into());
    assert_eq!(
        kinds("play"),
        [ScreenActionDefinition, ScreenButtonAction].into()
    );
    assert_eq!(
        kinds("options"),
        [ScreenDefinition, ScreenButtonTarget].into()
    );
    assert_eq!(kinds("ammo-count"), [HudBinding].into());
    assert_eq!(
        kinds("on-foot"),
        [InputContextDefinition, InputActionContext].into()
    );
    assert_eq!(
        kinds("menu"),
        [InputContextDefinition, InputContextParent].into()
    );
    assert_eq!(kinds("fire"), [InputActionDefinition].into());
    assert_eq!(kinds("walk-speed"), [GameSettingDefinition].into());
    assert_eq!(kinds("exit-door"), [GameplayRoleDefinition].into());
    assert_eq!(kinds("loot"), [DataDocumentDefinition].into());
    assert_eq!(
        kinds("data/loot.json"),
        [AssetFile, DataDocumentFile].into()
    );
    assert_eq!(
        kinds("textures/brick.png"),
        [AssetFile, MaterialTexture].into()
    );

    let spawn = find(root, "spawn");
    let editor_only = spawn
        .references
        .iter()
        .find(|reference| reference.kind == EditorOnlyObject)
        .unwrap();
    // An editor-only entry names one object by UUID, in the scene that
    // defines it.
    assert_eq!(editor_only.scenes, [Path::new("scenes/room.json")]);
    assert_eq!(
        editor_only.uuid,
        Some(crate::scene_fixture::object("scenes/room.json", "spawn"))
    );
    let fire = find(root, "fire");
    assert_eq!(fire.untyped[0].pointer, "/steps/0/action");
}

#[test]
fn reports_files_that_fail_to_load() {
    let folder = fixture();
    let root = folder.path();
    std::fs::write(
        root.join("scenes/broken.json"),
        r#"{"version": 1, "objects": [}"#,
    )
    .unwrap();
    std::fs::write(root.join("data/loot.json"), "{").unwrap();
    std::fs::write(
        root.join("scenes/yard.json"),
        r#"{"kind": "steelgum.scene", "version": 99, "uuid": "01900000-0000-7000-8000-000000000001", "objects": []}"#,
    )
    .unwrap();
    let query = Query {
        id: "door".into(),
        ..Query::default()
    };
    let report = find_references(root, &query).unwrap();
    let files: BTreeSet<_> = report
        .problems
        .iter()
        .map(|problem| problem.file.clone())
        .collect();
    assert_eq!(
        files,
        [
            "data/loot.json".into(),
            "playtests/door.json".into(),
            "scenes/broken.json".into(),
            "scenes/yard.json".into()
        ]
        .into()
    );
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem.message.contains("version 99"))
    );
    assert_eq!(
        report.definitions.len(),
        2,
        "the room and the shed still load"
    );
    assert!(find_references(root, &Query::default()).is_err());
}

#[test]
fn scripted_route_expectations_name_typed_objects_and_scenes() {
    let folder = fixture();
    let root = folder.path();
    let route = r#"{"scene": "scenes/room.json",
      "steps": [{"ticks": 1, "expect": [
        {"event": "interacted", "object": "door", "scene": "scenes/shed.json"}]}],
      "expect": [{"state": "logic.movers", "equals": {"door": "open"}, "object": "door"}]}"#;
    let route = self::route(route, "playtests/scripted.json");
    std::fs::write(root.join("playtests/scripted.json"), route).unwrap();
    let scripted = Path::new("playtests/scripted.json");
    let report = find(root, "door");
    let mut found: Vec<_> = (report.references.iter())
        .filter(|reference| reference.file == scripted)
        .map(|reference| {
            let mut scenes = reference.scenes.clone();
            scenes.sort();
            (reference.pointer.as_str(), reference.kind, scenes)
        })
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            (
                "/expect/0/object",
                RefKind::PlaytestExpectObject,
                vec!["scenes/room.json".into(), "scenes/yard.json".into()]
            ),
            (
                "/steps/0/expect/0/object",
                RefKind::PlaytestExpectObject,
                vec!["scenes/shed.json".into()]
            ),
        ]
    );
    assert!(
        // Only the game's own values, such as a state's expected keys, stay untyped.
        (report.untyped.iter())
            .filter(|found| found.file == scripted)
            .all(|found| found.pointer == "/expect/0/equals/door"),
        "{:?}",
        report.untyped
    );
    let shed = find(root, "scenes/shed.json");
    assert!(shed.references.iter().any(|reference| {
        reference.file == scripted && reference.kind == RefKind::PlaytestExpectScene
    }));
}

#[path = "references/rename_tests.rs"]
mod rename_tests;

#[path = "references/uuid_tests.rs"]
mod uuid_tests;

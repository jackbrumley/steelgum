//! The project upgrade on a small project with files of several kinds at
//! older versions.

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::*;
use crate::kinds::history::FIXTURE_PROJECT;

const MANIFEST: &str = r#"{
  "version": 1,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Fixture",
  "scene": "scenes/room.json",
  "runner": null,
  "assets": "assets",
  "input": {
    "contexts": [{"id": "play", "label": "Play"}],
    "actions": [{"id": "use", "label": "Use", "context": "play", "bindings": ["KeyE"]}]
  }
}
"#;

const ROOM: &str = r#"{"version": 6,
  "objects": [
    {"id": "door", "center": [0, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true, "material": "concrete"},
    {"id": "plate", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2}}
  ]}
"#;

const MATERIALS: &str = r#"{
  "version": 1,
  "materials": [
    {"id": "concrete", "name": "Concrete", "roughness": 1.0, "metallic": 0.0,
     "textures": {"base_color": "assets/concrete.png"},
     "uv": {"projection": "world_box", "tile_size": 2.0}}
  ]
}
"#;

const ROUTE: &str = r#"{
  "scene": "scenes/room.json",
  "expected_trigger": "plate",
  "expected_door": "door",
  "steps": [{"ticks": 45, "actions": ["use"]}]
}
"#;

/// This computer's dependencies, found on `PATH` and in the usual places.
fn dependencies() -> crate::dependencies::Context {
    crate::dependencies::Context {
        environment: crate::dependencies::Environment::current(),
        overrides: crate::dependencies::Overrides::new(),
        rust: crate::dependencies::RustPin::steelgum(),
    }
}

fn project(manifest: &str) -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let root = folder.path();
    for (path, text) in [
        ("steelgum.json", manifest),
        ("scenes/room.json", ROOM),
        ("materials.json", MATERIALS),
        ("playtests/door.json", ROUTE),
        ("assets/concrete.png", "png"),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        fs::write(path, text).expect("the fixture is written");
    }
    folder
}

fn read(root: &Path, path: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(root.join(path)).expect("readable")).expect("JSON")
}

#[test]
fn a_dry_run_plans_every_file_and_writes_nothing() {
    let folder = project(MANIFEST);
    let root = folder.path();
    let plan = upgrade_project(root, true, &dependencies()).expect("the plan");
    let planned: Vec<(&str, u32, u32)> = plan
        .files
        .iter()
        .map(|file| (file.path.to_str().expect("UTF-8"), file.from, file.to))
        .collect();
    assert_eq!(
        planned,
        // Scenes first, whose labels the manifest and the rest look up.
        [
            ("scenes/room.json", 6, 7),
            ("steelgum.json", 1, 2),
            ("materials.json", 1, 2),
            ("playtests/door.json", 1, 2),
        ]
    );
    assert_eq!(plan.sidecars.len(), 1, "{plan:?}");
    assert_eq!(plan.sidecars[0].file, Path::new("assets/concrete.png"));
    assert_eq!(
        fs::read_to_string(root.join("scenes/room.json")).expect("read"),
        ROOM
    );
    assert!(!root.join("assets/concrete.png.uid").exists());
}

#[test]
fn the_upgrade_writes_every_file_and_a_second_run_changes_nothing() {
    let folder = project(MANIFEST);
    let root = folder.path();
    let done = upgrade_project(root, false, &dependencies()).expect("the upgrade");
    assert_eq!(done.files.len(), 4);
    assert!(root.join("assets/concrete.png.uid").is_file());
    let manifest = read(root, "steelgum.json");
    assert_eq!(manifest["kind"], "steelgum.project");
    assert_eq!(manifest["version"], 2);
    let scene = read(root, "scenes/room.json");
    assert_eq!(scene["version"], 7);
    // Every reference resolves to the record it named before.
    let door = &scene["objects"][0];
    assert_eq!(scene["objects"][1]["behavior"]["target"], door["uuid"]);
    let materials = read(root, "materials.json");
    assert_eq!(door["material"], materials["materials"][0]["uuid"]);
    // Every loader accepts the result.
    crate::project::ProjectManifest::discover(root)
        .expect("the manifest loads")
        .expect("a manifest");
    crate::Scene::from_json(&fs::read_to_string(root.join("scenes/room.json")).expect("read"))
        .expect("the scene loads");
    let before: Vec<_> = ["steelgum.json", "scenes/room.json", "materials.json"]
        .iter()
        .map(|path| fs::read(root.join(path)).expect("read"))
        .collect();
    let again = upgrade_project(root, false, &dependencies()).expect("the second run");
    assert!(again.is_current(), "{again:?}");
    // The four files and the new sidecar.
    assert_eq!(again.current, 5);
    let after: Vec<_> = ["steelgum.json", "scenes/room.json", "materials.json"]
        .iter()
        .map(|path| fs::read(root.join(path)).expect("read"))
        .collect();
    assert_eq!(before, after);
}

#[test]
fn two_runs_at_different_paths_write_the_same_bytes() {
    let first = project(MANIFEST);
    let second = project(MANIFEST);
    upgrade_project(first.path(), false, &dependencies()).expect("the first upgrade");
    upgrade_project(second.path(), false, &dependencies()).expect("the second upgrade");
    for path in [
        "steelgum.json",
        "scenes/room.json",
        "materials.json",
        "playtests/door.json",
    ] {
        assert_eq!(
            fs::read(first.path().join(path)).expect("read"),
            fs::read(second.path().join(path)).expect("read"),
            "{path}"
        );
    }
}

#[test]
fn a_project_without_a_uuid_is_refused_and_left_alone() {
    let manifest = MANIFEST.replace(&format!("  \"uuid\": \"{FIXTURE_PROJECT}\",\n"), "");
    let folder = project(&manifest);
    let error =
        upgrade_project(folder.path(), false, &dependencies()).expect_err("no project UUID");
    assert!(matches!(error, UpgradeError::NoProjectUuid), "{error}");
    assert_eq!(
        fs::read_to_string(folder.path().join("scenes/room.json")).expect("read"),
        ROOM
    );
}

/// Every orphan or broken sidecar is named, and nothing is written, so
/// the upgrade never derives sidecars from a partial file index.
#[test]
fn a_project_with_broken_sidecars_is_refused_and_left_alone() {
    let folder = project(MANIFEST);
    let root = folder.path();
    let orphan = r#"{"kind": "steelgum.file-identity", "version": 1, "uuid": "01900000-0000-7000-8000-0000000000aa"}"#;
    fs::write(root.join("assets/gone.png.uid"), orphan).expect("the orphan is written");
    fs::write(root.join("assets/concrete.png.uid"), r#"{"version": 1}"#)
        .expect("the broken sidecar is written");
    let error = upgrade_project(root, false, &dependencies()).expect_err("broken sidecars");
    assert!(
        matches!(error, UpgradeError::BrokenSidecars { .. }),
        "{error}"
    );
    let report = steelgum_platform::error_chain::ErrorChain(&error).to_string();
    for named in [
        "2 sidecars are broken",
        "assets/gone.png",
        "assets/concrete.png.uid",
    ] {
        assert!(report.contains(named), "{named} in {report}");
    }
    assert!(report.contains("orphan sidecar"), "{report}");
    assert_eq!(
        fs::read_to_string(root.join("scenes/room.json")).expect("read"),
        ROOM
    );
}

#[test]
fn a_folder_without_a_manifest_is_not_a_project() {
    let folder = tempfile::tempdir().expect("a folder");
    let error = upgrade_project(folder.path(), true, &dependencies()).expect_err("no manifest");
    assert!(matches!(error, UpgradeError::NotAProject { .. }), "{error}");
}

#[test]
fn location_patterns_match_folders_and_names() {
    use crate::kinds::pattern::matches;
    assert!(matches("**/*.clip.json", Path::new("a/b/walk.clip.json")));
    assert!(matches("**/*.clip.json", Path::new("walk.clip.json")));
    assert!(matches(
        "**/previews/*.json",
        Path::new("assets/previews/rock.json")
    ));
    assert!(!matches(
        "**/previews/*.json",
        Path::new("assets/previews/a/rock.json")
    ));
    assert!(!matches("**/*.uid", Path::new("assets/rock.png")));
}

#[test]
fn the_game_ledger_is_raised_by_its_own_script_in_the_same_batch() {
    let folder = project(MANIFEST);
    let root = folder.path();
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/steelgum.game-ledger");
    let before = fs::read_to_string(schemas.join("v2-to-v3.before.json")).expect("the fixture");
    fs::write(root.join(LEDGER_FILE), &before).expect("the ledger is written");
    let plan = upgrade_project(root, true, &dependencies()).expect("the plan");
    let ledger = plan
        .files
        .iter()
        .find(|file| file.path == Path::new(LEDGER_FILE))
        .expect("the ledger is planned");
    assert_eq!((ledger.from, ledger.to), (2, 3));
    upgrade_project(root, false, &dependencies()).expect("the upgrade");
    let after: Value = serde_json::from_str(
        &fs::read_to_string(schemas.join("v2-to-v3.after.json")).expect("read"),
    )
    .expect("JSON");
    assert_eq!(read(root, LEDGER_FILE), after);
    let text = fs::read_to_string(root.join(LEDGER_FILE)).expect("read");
    assert!(
        text.starts_with("{\n  \"kind\""),
        "the header comes first: {text}"
    );
}

#[test]
fn a_second_run_counts_every_current_file_including_the_ledger() {
    let folder = project(MANIFEST);
    let root = folder.path();
    let schemas = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../schemas/steelgum.game-ledger");
    let before = fs::read_to_string(schemas.join("v2-to-v3.before.json")).expect("the fixture");
    fs::write(root.join(LEDGER_FILE), &before).expect("the ledger is written");
    let done = upgrade_project(root, false, &dependencies()).expect("the upgrade");
    // The manifest, scene, materials, route and ledger.
    assert_eq!(done.files.len(), 5);
    let again = upgrade_project(root, false, &dependencies()).expect("the second run");
    assert!(again.is_current(), "{again:?}");
    // The four files, the new sidecar and the ledger.
    assert_eq!(again.current, 6);
}

/// The manifest with references to the room's objects and a preview model
/// file, by label and path as version 1 stored them.
const REFERENCING_MANIFEST: &str = r#"{
  "version": 1,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Fixture",
  "scene": "scenes/room.json",
  "runner": null,
  "assets": "assets",
  "gameplay_bindings": [{"scene": "scenes/room.json", "role": "door", "object": "door", "requirement": "solid"}],
  "rendering": {
    "environment": {"background": [0, 0, 0], "ambient_brightness": 100, "sun_illuminance": 1000,
      "sun_from": [0, 1, 0], "sun_shadows": false},
    "editor_only_objects": ["plate"],
    "scenes": [{"scene": "scenes/room.json",
      "editor_camera_start": {"anchor": "plate", "offset": [0, 1, 0], "yaw_degrees": 0, "pitch_degrees": 0},
      "preview_models": [{"asset": "assets/door.preview.json", "objects": ["door"]}]}]
  }
}
"#;

/// A version 1 preview model file: parts and nothing else.
const PREVIEW_V1: &str = r#"{"parts":[{"positions":[[0,0,0],[1,0,0],[0,1,0]],"normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],"indices":[0,1,2],"roughness":0.5}]}"#;

#[test]
fn the_manifest_is_raised_after_the_scenes_with_their_object_uuids() {
    let folder = project(REFERENCING_MANIFEST);
    let root = folder.path();
    fs::write(root.join("assets/door.preview.json"), PREVIEW_V1).expect("the preview model");
    upgrade_project(root, false, &dependencies()).expect("the upgrade");
    let scene = read(root, "scenes/room.json");
    let (door, plate) = (&scene["objects"][0]["uuid"], &scene["objects"][1]["uuid"]);
    let manifest = read(root, "steelgum.json");
    assert_eq!(manifest["scene"], scene["uuid"]);
    let binding = &manifest["gameplay_bindings"][0];
    assert_eq!(
        (&binding["scene"], &binding["object"]),
        (&scene["uuid"], door)
    );
    let rendering = &manifest["rendering"];
    assert_eq!(rendering["editor_only_objects"], serde_json::json!([plate]));
    let settings = &rendering["scenes"][0];
    assert_eq!(settings["scene"], scene["uuid"]);
    assert_eq!(&settings["editor_camera_start"]["anchor"], plate);
    let model = &settings["preview_models"][0];
    assert_eq!(model["objects"], serde_json::json!([door]));
    // The asset names the preview model by the UUID the file now stores,
    // with no sidecar.
    let preview = read(root, "assets/door.preview.json");
    assert_eq!(model["asset"], preview["uuid"]);
    assert!(!root.join("assets/door.preview.json.uid").exists());
    let manifest = crate::project::ProjectManifest::discover(root)
        .expect("the manifest loads")
        .expect("a manifest");
    let files = crate::identity::project_files::ProjectFiles::load(root).expect("the files");
    let binding = &manifest.rendering.as_ref().expect("rendering").scenes[0].preview_models[0];
    assert_eq!(
        binding.asset_path(&files).expect("the asset resolves"),
        Path::new("assets/door.preview.json")
    );
    let again = upgrade_project(root, false, &dependencies()).expect("the second run");
    assert!(again.is_current(), "{again:?}");
}

/// An older project that keeps its scenes in `levels/`: the manifest names
/// the starting scene there, and a second scene beside it is reached
/// through an exit.
const LEVELS_MANIFEST: &str = r#"{
  "version": 1,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Levels",
  "scene": "levels/room.json",
  "runner": null,
  "assets": null,
  "gameplay_bindings": [{"scene": "levels/hall.json", "role": "arrival", "object": "arrival"}]
}
"#;

const LEVELS_ROOM: &str = r#"{"version": 6,
  "objects": [
    {"id": "exit", "center": [0, 0.05, 2], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
     "behavior": {"kind": "enter_scene", "scene": "levels/hall.json", "arrival": "arrival"}}
  ]}
"#;

const LEVELS_HALL: &str = r#"{"version": 6,
  "objects": [
    {"id": "arrival", "center": [0, 0.05, 0], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false}
  ]}
"#;

/// JSON beside the scenes that is not a scene, and so stays where it is.
const LEVELS_NOTES: &str = "{\"title\": \"Not a scene\"}\n";

fn levels_project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let root = folder.path();
    for (path, text) in [
        ("steelgum.json", LEVELS_MANIFEST),
        ("levels/room.json", LEVELS_ROOM),
        ("levels/hall.json", LEVELS_HALL),
        ("levels/notes.json", LEVELS_NOTES),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        fs::write(path, text).expect("the fixture is written");
    }
    folder
}

/// The UUID the migration derives for the scene that was at `path`.
fn derived_scene(path: &str) -> String {
    crate::scene_fixture::scene(path).to_string()
}

#[test]
fn a_dry_run_plans_the_scene_moves_and_writes_nothing() {
    let folder = levels_project();
    let root = folder.path();
    let plan = upgrade_project(root, true, &dependencies()).expect("the plan");
    let moves: Vec<(&Path, Option<&Path>)> = plan
        .files
        .iter()
        .map(|file| (file.path.as_path(), file.moved_from.as_deref()))
        .collect();
    assert_eq!(
        moves,
        [
            (
                Path::new("scenes/hall.json"),
                Some(Path::new("levels/hall.json"))
            ),
            (
                Path::new("scenes/room.json"),
                Some(Path::new("levels/room.json"))
            ),
            (Path::new("steelgum.json"), None),
        ]
    );
    assert!(!root.join("scenes").exists());
    for (path, text) in [
        ("steelgum.json", LEVELS_MANIFEST),
        ("levels/room.json", LEVELS_ROOM),
        ("levels/hall.json", LEVELS_HALL),
    ] {
        assert_eq!(fs::read_to_string(root.join(path)).expect("read"), text);
    }
}

#[test]
fn the_upgrade_moves_older_scenes_into_the_scene_folder_with_their_uuids() {
    let folder = levels_project();
    let root = folder.path();
    let done = upgrade_project(root, false, &dependencies()).expect("the upgrade");
    let room = done
        .files
        .iter()
        .find(|file| file.path == Path::new("scenes/room.json"))
        .expect("the starting scene is planned");
    assert_eq!(
        room.moved_from.as_deref(),
        Some(Path::new("levels/room.json"))
    );
    assert_eq!((room.from, room.to), (6, crate::SCENE_VERSION));
    for gone in ["levels/room.json", "levels/hall.json"] {
        assert!(!root.join(gone).exists(), "{gone} was left behind");
    }
    assert_eq!(
        fs::read_to_string(root.join("levels/notes.json")).expect("read"),
        LEVELS_NOTES
    );
    // Each scene keeps the UUID derived from the path it had, so the exit
    // between them still names its destination and arrival.
    let room = read(root, "scenes/room.json");
    let hall = read(root, "scenes/hall.json");
    assert_eq!(room["uuid"], derived_scene("levels/room.json"));
    assert_eq!(hall["uuid"], derived_scene("levels/hall.json"));
    let exit = &room["objects"][0]["behavior"];
    assert_eq!(exit["scene"], hall["uuid"]);
    assert_eq!(exit["arrival"], hall["objects"][0]["uuid"]);
    let linked = crate::scene_links::LinkedScenes::load(root, Path::new("scenes/room.json"))
        .expect("the exit resolves");
    assert_eq!(linked.iter().count(), 2);
    // The manifest names the scenes and the bound object by the UUIDs
    // they keep when they move.
    let manifest = crate::project::ProjectManifest::discover(root)
        .expect("the manifest loads")
        .expect("a manifest");
    assert_eq!(
        manifest.scene.to_string(),
        derived_scene("levels/room.json")
    );
    assert_eq!(
        manifest.starting_scene(root).expect("the starting scene"),
        Path::new("scenes/room.json")
    );
    let binding = &manifest.gameplay_bindings[0];
    assert_eq!(binding.scene.to_string(), derived_scene("levels/hall.json"));
    assert_eq!(binding.object.to_string(), hall["objects"][0]["uuid"]);

    let again = upgrade_project(root, false, &dependencies()).expect("the second run");
    assert!(again.is_current(), "{again:?}");
    assert_eq!(again.current, 3);
}

#[test]
fn a_scene_that_would_move_onto_another_is_refused_and_nothing_is_written() {
    let folder = levels_project();
    let root = folder.path();
    fs::create_dir(root.join("scenes")).expect("the scene folder");
    fs::write(root.join("scenes/hall.json"), LEVELS_HALL).expect("the other scene");
    let error = upgrade_project(root, false, &dependencies()).expect_err("a collision");
    assert!(
        matches!(
            &error,
            UpgradeError::SceneMove { path, destination, other }
                if path == Path::new("levels/hall.json")
                    && destination == Path::new("scenes/hall.json")
                    && other == Path::new("scenes/hall.json")
        ),
        "{error}"
    );
    for (path, text) in [
        ("steelgum.json", LEVELS_MANIFEST),
        ("levels/room.json", LEVELS_ROOM),
        ("levels/hall.json", LEVELS_HALL),
        ("scenes/hall.json", LEVELS_HALL),
    ] {
        assert_eq!(fs::read_to_string(root.join(path)).expect("read"), text);
    }
    assert!(!root.join("scenes/room.json").exists());
}

/// A current manifest that declares the game kind `fixture.loot` and one
/// document of it.
const GAME_MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Fixture",
  "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
  "runner": null,
  "assets": "assets",
  "game": {"id": "fixture", "kinds": [{"id": "fixture.loot", "version": 1}]},
  "data_documents": [{"id": "loot", "label": "Loot", "path": "data/loot.json", "kind": "fixture.loot"}]
}
"#;

const LOOT_SCHEMA: &str = r#"{
  "title": "Loot", "description": "What a crate drops.",
  "type": "object", "required": ["kind", "version", "drops"],
  "properties": {
    "kind": {"const": "fixture.loot", "description": "The document kind. Every Steelgum file names its kind."},
    "version": {"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."},
    "drops": {"type": "array", "items": {"type": "string"}}
  }
}"#;

#[test]
fn the_upgrade_finds_and_checks_the_games_own_kinds() {
    let folder = project(GAME_MANIFEST);
    let root = folder.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
        fs::write(path, text).expect("the fixture is written");
    };
    write("schemas/fixture.loot/v1.json", LOOT_SCHEMA);
    write("data/loot.json", r#"{"drops": ["ammo"]}"#);
    let error = upgrade_project(root, true, &dependencies())
        .expect_err("a game document without its header");
    let message = ErrorChain(&error).to_string();
    assert!(
        message.contains("data/loot.json")
            && message.contains("needs the header \"kind\": \"fixture.loot\", \"version\": 1"),
        "{message}"
    );

    write(
        "data/loot.json",
        r#"{"kind": "fixture.loot", "version": 1, "drops": ["ammo"]}"#,
    );
    let plan = upgrade_project(root, true, &dependencies()).expect("the plan");
    assert!(
        plan.files.iter().all(|file| file.kind != "fixture.loot"),
        "{plan:?}"
    );
    // The manifest and the game document are already current.
    assert_eq!(plan.current, 2, "{plan:?}");
}

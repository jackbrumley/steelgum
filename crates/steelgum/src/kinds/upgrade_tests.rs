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
    let plan = upgrade_project(root, true).expect("the plan");
    let planned: Vec<(&str, u32, u32)> = plan
        .files
        .iter()
        .map(|file| (file.path.to_str().expect("UTF-8"), file.from, file.to))
        .collect();
    assert_eq!(
        planned,
        // The manifest first, then scenes, whose labels the rest look up.
        [
            ("steelgum.json", 1, 2),
            ("scenes/room.json", 6, 7),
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
    let done = upgrade_project(root, false).expect("the upgrade");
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
    let again = upgrade_project(root, false).expect("the second run");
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
    upgrade_project(first.path(), false).expect("the first upgrade");
    upgrade_project(second.path(), false).expect("the second upgrade");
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
    let error = upgrade_project(folder.path(), false).expect_err("no project UUID");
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
    let error = upgrade_project(root, false).expect_err("broken sidecars");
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
    let error = upgrade_project(folder.path(), true).expect_err("no manifest");
    assert!(matches!(error, UpgradeError::NotAProject { .. }), "{error}");
}

#[test]
fn location_patterns_match_folders_and_names() {
    use super::discover::matches;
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
    let plan = upgrade_project(root, true).expect("the plan");
    let ledger = plan
        .files
        .iter()
        .find(|file| file.path == Path::new(LEDGER_FILE))
        .expect("the ledger is planned");
    assert_eq!((ledger.from, ledger.to), (2, 3));
    upgrade_project(root, false).expect("the upgrade");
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

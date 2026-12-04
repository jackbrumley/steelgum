use std::path::Path;

use super::field_path::pointer_at;
use super::*;

const MANIFEST: &str = r#"{"version": 1, "name": "Test", "scene": "scenes/room.json"}"#;
const FLOOR: &str =
    r#"{"id": "floor", "center": [0, 0, 0], "size": [4, 1, 4], "color": [1, 2, 3], "solid": true}"#;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temporary project");
    for (path, text) in files {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().expect("a parent folder")).expect("folder");
        std::fs::write(path, text).expect("fixture file");
    }
    root
}

fn scene(version: u32, objects: &str) -> String {
    format!(r#"{{"version": {version}, "objects": [{objects}]}}"#)
}

fn errors(root: &Path) -> Vec<Problem> {
    let report = check_project(root);
    assert_eq!(report.valid, report.errors.is_empty());
    report.errors
}

#[test]
fn a_valid_project_has_no_errors_and_lists_what_it_read() {
    let room = scene(5, FLOOR);
    let root = project(&[(MANIFEST_FILE, MANIFEST), ("scenes/room.json", &room)]);
    let report = check_project(root.path());
    assert!(report.valid, "{:?}", report.errors);
    assert_eq!(
        report.checked,
        [
            PathBuf::from(MANIFEST_FILE),
            PathBuf::from("scenes/room.json")
        ]
    );
    assert_eq!(report.engine.scene_version, crate::SCENE_VERSION);
}

#[test]
fn names_every_unknown_field_with_its_pointer() {
    let manifest = r#"{"version": 1, "name": "Test", "scene": "scenes/room.json",
        "lighting": {"sun": 1}}"#;
    let room = scene(
        5,
        r#"{"id": "floor", "center": [0, 0, 0], "size": [4, 1, 4], "color": [1, 2, 3],
            "solid": true, "glow": 2, "sound": "hum"}"#,
    );
    let root = project(&[(MANIFEST_FILE, manifest), ("scenes/room.json", &room)]);
    let found: Vec<_> = errors(root.path())
        .into_iter()
        .map(|problem| (problem.file, problem.field, problem.kind))
        .collect();
    assert_eq!(
        found,
        [
            (
                PathBuf::from(MANIFEST_FILE),
                "/lighting".to_owned(),
                ProblemKind::UnknownField
            ),
            (
                PathBuf::from("scenes/room.json"),
                "/objects/0/glow".to_owned(),
                ProblemKind::UnknownField
            ),
            (
                PathBuf::from("scenes/room.json"),
                "/objects/0/sound".to_owned(),
                ProblemKind::UnknownField
            ),
        ]
    );
}

#[test]
fn names_an_unknown_field_inside_a_tagged_behavior() {
    let room = scene(
        5,
        &format!(
            r#"{FLOOR}, {{"id": "door", "center": [0, 0, 0], "size": [1, 2, 1],
            "color": [0, 0, 0], "solid": true,
            "behavior": {{"kind": "open_door_on_enter", "target": "floor", "lift": 1, "speed": 2}}}}"#
        ),
    );
    let root = project(&[(MANIFEST_FILE, MANIFEST), ("scenes/room.json", &room)]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, ProblemKind::UnknownField);
    assert_eq!(problems[0].field, "/objects/1/behavior/speed");
}

#[test]
fn reports_a_newer_scene_version_as_needing_a_newer_engine() {
    let newer = crate::SCENE_VERSION + 1;
    let room = scene(newer, FLOOR);
    let root = project(&[(MANIFEST_FILE, MANIFEST), ("scenes/room.json", &room)]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, ProblemKind::NewerVersion);
    assert_eq!(problems[0].field, "/version");
    assert_eq!(
        problems[0].message,
        format!(
            "needs a newer Steelgum: scene version {newer}, this engine supports up to {}",
            crate::SCENE_VERSION
        )
    );
}

#[test]
fn reports_a_newer_project_version_and_still_checks_its_scenes() {
    let manifest = r#"{"version": 2, "name": "Test", "scene": "scenes/room.json"}"#;
    let room = scene(5, r#"{"id": "Bad ID"}"#);
    let root = project(&[(MANIFEST_FILE, manifest), ("scenes/room.json", &room)]);
    let problems = errors(root.path());
    assert_eq!(problems[0].kind, ProblemKind::NewerVersion);
    assert!(problems[0].message.contains("project version 2"));
    assert_eq!(problems[1].file, Path::new("scenes/room.json"));
    assert_eq!(problems[1].field, "/objects/0");
    assert!(problems[1].message.contains("missing field"));
}

#[test]
fn reports_an_unknown_material_reference_at_the_object() {
    let materials = r#"{"version": 1, "materials": []}"#;
    let room = scene(
        5,
        &format!(
            r#"{FLOOR}, {{"id": "crate", "center": [0, 0, 0], "size": [1, 1, 1],
            "color": [0, 0, 0], "solid": true, "material": "oak"}}"#
        ),
    );
    let root = project(&[
        (MANIFEST_FILE, MANIFEST),
        ("materials.json", materials),
        ("scenes/room.json", &room),
    ]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, ProblemKind::Reference);
    assert_eq!(problems[0].field, "/objects/1/material");
    assert!(problems[0].message.contains("oak"));
}

#[test]
fn reports_a_scene_link_to_a_missing_arrival() {
    let room = scene(
        5,
        &format!(
            r#"{FLOOR}, {{"id": "exit", "center": [0, 0, 0], "size": [1, 1, 1],
            "color": [0, 0, 0], "solid": false,
            "behavior": {{"kind": "enter_scene", "scene": "scenes/hall.json", "arrival": "gone"}}}}"#
        ),
    );
    let hall = scene(5, FLOOR);
    let root = project(&[
        (MANIFEST_FILE, MANIFEST),
        ("scenes/room.json", &room),
        ("scenes/hall.json", &hall),
    ]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, ProblemKind::Reference);
    assert_eq!(problems[0].file, Path::new("scenes/room.json"));
    assert!(problems[0].message.contains("gone"));
}

#[test]
fn reports_syntax_and_a_missing_starting_scene() {
    let root = project(&[
        (MANIFEST_FILE, MANIFEST),
        ("scenes/other.json", "{\"version\": 5,"),
    ]);
    let problems = errors(root.path());
    let kinds: Vec<_> = problems
        .iter()
        .map(|problem| (problem.file.clone(), problem.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            (PathBuf::from("scenes/other.json"), ProblemKind::Syntax),
            (PathBuf::from("scenes/room.json"), ProblemKind::Unreadable),
        ]
    );
}

#[test]
fn reports_a_folder_without_a_manifest() {
    let root = project(&[]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].kind, ProblemKind::Missing);
}

#[test]
fn checks_registered_data_against_the_game_schema() {
    let manifest = r#"{"version": 1, "name": "Test", "scene": "scenes/room.json",
        "data_documents": [
            {"id": "weapons", "label": "Weapons", "path": "data/weapons.json", "schema": "data/schema.json"},
            {"id": "maps", "label": "Maps", "path": "data/maps.json"}
        ]}"#;
    let schema = r#"{"type": "object", "properties": {"count": {"type": "integer"}}}"#;
    let room = scene(5, FLOOR);
    let root = project(&[
        (MANIFEST_FILE, manifest),
        ("scenes/room.json", &room),
        ("data/schema.json", schema),
        ("data/weapons.json", r#"{"count": "three"}"#),
    ]);
    let report = check_project(root.path());
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert_eq!(report.errors[0].kind, ProblemKind::Schema);
    assert_eq!(report.errors[0].field, "/count");
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, ProblemKind::Missing);
    assert_eq!(report.warnings[0].file, Path::new("data/maps.json"));
}

/// A starting room whose exit leads to a second room holding the trigger and door.
fn connected_rooms(trigger: &str) -> tempfile::TempDir {
    let marker = |id: &str| {
        format!(
            r#"{{"id": "{id}", "center": [0, 0, 0], "size": [1, 1, 1], "color": [0, 0, 0], "solid": false}}"#
        )
    };
    let room = scene(
        5,
        &format!(
            r#"{FLOOR}, {{"id": "exit", "center": [3, 0, 0], "size": [1, 1, 1],
            "color": [0, 0, 0], "solid": false,
            "behavior": {{"kind": "enter_scene", "scene": "scenes/hall.json", "arrival": "start"}}}}"#
        ),
    );
    let hall = scene(
        5,
        &format!(
            "{FLOOR}, {}, {}, {}",
            marker("start"),
            marker("pad"),
            marker("door")
        ),
    );
    let route = format!(
        r#"{{"scene": "scenes/room.json", "expected_trigger": "{trigger}", "expected_door": "door",
        "expected_transitions": [{{"from": "scenes/room.json", "exit": "exit",
            "to": "scenes/hall.json", "arrival": "start"}}]}}"#
    );
    project(&[
        (MANIFEST_FILE, MANIFEST),
        ("scenes/room.json", &room),
        ("scenes/hall.json", &hall),
        ("playtests/connected.json", &route),
    ])
}

#[test]
fn finds_route_objects_in_a_scene_the_route_reaches() {
    let root = connected_rooms("pad");
    let problems = errors(root.path());
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn lists_the_scenes_searched_for_a_missing_route_object() {
    let root = connected_rooms("lever");
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].file, Path::new("playtests/connected.json"));
    assert!(
        problems[0].message.contains(
            "\"lever\", which is not found in any reachable scene \
             (searched scenes/hall.json, scenes/room.json)"
        ),
        "{}",
        problems[0].message
    );
}

#[test]
fn finds_the_pointer_at_a_position() {
    let text = "{\n  \"a\": [1, {\"b\": tru}],\n  \"c\": 2\n}";
    assert_eq!(pointer_at(text, 2, 18), "/a/1/b");
    assert_eq!(pointer_at(text, 3, 5), "/c");
    assert_eq!(pointer_at("{\"x/y\": 1}", 1, 6), "/x~1y");
}

use std::path::Path;

use super::field_path::pointer_at;
use super::*;

const MANIFEST: &str = r#"{"kind": "steelgum.project", "version": 2, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Test", "scene": "2b07fb6b-87fe-5113-a764-17fb82174732"}"#;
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

/// A version 5 scene at `path`, raised to the current version.
fn scene(path: &str, objects: &str) -> String {
    crate::scene_fixture::upgrade(
        &format!(r#"{{"version": 5, "objects": [{objects}]}}"#),
        path,
    )
}

fn errors(root: &Path) -> Vec<Problem> {
    let report = check_project(root);
    assert_eq!(report.valid, report.errors.is_empty());
    report.errors
}

#[test]
fn a_valid_project_has_no_errors_and_lists_what_it_read() {
    let room = scene("scenes/room.json", FLOOR);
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
    let manifest = r#"{"kind": "steelgum.project", "version": 2, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Test", "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
        "lighting": {"sun": 1}}"#;
    let room = scene(
        "scenes/room.json",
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
        "scenes/room.json",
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
    let room = format!(
        r#"{{"kind": "steelgum.scene", "version": {newer}, "uuid": "01900000-0000-7000-8000-000000000001", "objects": []}}"#
    );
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
    let manifest = r#"{"kind": "steelgum.project", "version": 3, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Test", "scene": "2b07fb6b-87fe-5113-a764-17fb82174732"}"#;
    let room = scene("scenes/room.json", r#"{"id": "Bad ID"}"#);
    let root = project(&[(MANIFEST_FILE, manifest), ("scenes/room.json", &room)]);
    let problems = errors(root.path());
    assert_eq!(problems[0].kind, ProblemKind::NewerVersion);
    assert!(problems[0].message.contains("project version 3"));
    assert_eq!(problems[1].file, Path::new("scenes/room.json"));
    assert_eq!(problems[1].field, "/objects/0");
    assert!(problems[1].message.contains("missing field"));
}

#[test]
fn reports_an_unknown_material_reference_at_the_object() {
    let materials = r#"{"kind": "steelgum.surface-materials", "version": 2, "materials": []}"#;
    let room = scene(
        "scenes/room.json",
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
    assert!(problems[0].message.contains("crate"), "{problems:?}");
}

#[test]
fn reports_a_scene_link_to_a_missing_arrival() {
    let room = scene(
        "scenes/room.json",
        &format!(
            r#"{FLOOR}, {{"id": "exit", "center": [0, 0, 0], "size": [1, 1, 1],
            "color": [0, 0, 0], "solid": false,
            "behavior": {{"kind": "enter_scene", "scene": "scenes/hall.json", "arrival": "gone"}}}}"#
        ),
    );
    let hall = scene("scenes/hall.json", FLOOR);
    let root = project(&[
        (MANIFEST_FILE, MANIFEST),
        ("scenes/room.json", &room),
        ("scenes/hall.json", &hall),
    ]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, ProblemKind::Reference);
    assert_eq!(problems[0].file, Path::new("scenes/room.json"));
    let gone = crate::scene_fixture::object("scenes/hall.json", "gone");
    assert!(
        problems[0].message.contains(&gone.to_string()),
        "{problems:?}"
    );
}

#[test]
fn reports_syntax_and_a_missing_starting_scene() {
    let root = project(&[
        (MANIFEST_FILE, MANIFEST),
        ("scenes/other.json", "{\"version\": 5,"),
    ]);
    // A broken scene may be the starting one, so only it is reported.
    let problems = errors(root.path());
    let kinds: Vec<_> = problems
        .iter()
        .map(|problem| (problem.file.clone(), problem.kind))
        .collect();
    assert_eq!(
        kinds,
        [(PathBuf::from("scenes/other.json"), ProblemKind::Syntax)]
    );
    std::fs::remove_file(root.path().join("scenes/other.json")).unwrap();
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].file, Path::new(MANIFEST_FILE));
    assert_eq!(problems[0].kind, ProblemKind::Reference);
    assert_eq!(problems[0].field, "/scene");
    assert!(
        problems[0].message.contains(crate::scene_fixture::ROOM),
        "{problems:?}"
    );
}

#[test]
fn reports_a_folder_without_a_manifest() {
    let root = project(&[]);
    let problems = errors(root.path());
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].kind, ProblemKind::Missing);
}

/// The schema of the game kind `test.NAME` version 1: an object with a
/// whole-number `count`.
fn game_kind_schema(name: &str) -> String {
    format!(
        r#"{{"title": "{name}", "description": "A test kind.", "type": "object", "required": ["kind", "version"],
        "properties": {{
            "kind": {{"const": "test.{name}", "description": "The document kind. Every Steelgum file names its kind."}},
            "version": {{"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."}},
            "count": {{"type": "integer"}}
        }}}}"#
    )
}

#[test]
fn checks_game_documents_and_their_kinds_history() {
    let manifest = r#"{"kind": "steelgum.project", "version": 2, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Test", "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
        "game": {"id": "test", "kinds": [{"id": "test.weapons", "version": 1}, {"id": "test.maps", "version": 1}]},
        "data_documents": [
            {"id": "weapons", "label": "Weapons", "path": "data/weapons.json", "kind": "test.weapons"},
            {"id": "maps", "label": "Maps", "path": "data/maps.json", "kind": "test.maps"}
        ]}"#;
    let room = scene("scenes/room.json", FLOOR);
    let (weapons, maps) = (game_kind_schema("weapons"), game_kind_schema("maps"));
    let root = project(&[
        (MANIFEST_FILE, manifest),
        ("scenes/room.json", &room),
        ("schemas/test.weapons/v1.json", &weapons),
        (
            "schemas/test.weapons/example.json",
            r#"{"kind": "test.weapons", "version": 1, "count": 3}"#,
        ),
        ("schemas/test.maps/v1.json", &maps),
        (
            "data/weapons.json",
            r#"{"kind": "test.weapons", "version": 1, "count": "three"}"#,
        ),
    ]);
    let report = check_project(root.path());
    assert_eq!(report.errors.len(), 2, "{:?}", report.errors);
    assert_eq!(report.errors[0].file, Path::new("schemas/test.maps"));
    assert!(
        report.errors[0]
            .message
            .contains("test.maps needs example.json"),
        "{:?}",
        report.errors[0]
    );
    assert_eq!(report.errors[1].kind, ProblemKind::Schema);
    assert_eq!(report.errors[1].field, "/count");
    assert_eq!(report.warnings.len(), 1);
    assert_eq!(report.warnings[0].kind, ProblemKind::Missing);
    assert_eq!(report.warnings[0].file, Path::new("data/maps.json"));
}

#[test]
fn reports_a_game_kind_without_its_schema() {
    let manifest = r#"{"kind": "steelgum.project", "version": 2, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Test", "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
        "game": {"id": "test", "kinds": [{"id": "test.weapons", "version": 1}]},
        "data_documents": [
            {"id": "weapons", "label": "Weapons", "path": "data/weapons.json", "kind": "test.weapons"}
        ]}"#;
    let room = scene("scenes/room.json", FLOOR);
    let root = project(&[(MANIFEST_FILE, manifest), ("scenes/room.json", &room)]);
    let report = check_project(root.path());
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert_eq!(report.errors[0].field, "/game");
    assert!(
        report.errors[0]
            .message
            .contains("could not read its schema schemas/test.weapons/v1.json"),
        "{:?}",
        report.errors[0]
    );
}

/// A starting room whose exit leads to a second room holding the trigger and door.
fn connected_rooms(trigger: &str) -> tempfile::TempDir {
    let marker = |id: &str| {
        format!(
            r#"{{"id": "{id}", "center": [0, 0, 0], "size": [1, 1, 1], "color": [0, 0, 0], "solid": false}}"#
        )
    };
    let room = scene(
        "scenes/room.json",
        &format!(
            r#"{FLOOR}, {{"id": "exit", "center": [3, 0, 0], "size": [1, 1, 1],
            "color": [0, 0, 0], "solid": false,
            "behavior": {{"kind": "enter_scene", "scene": "scenes/hall.json", "arrival": "start"}}}}"#
        ),
    );
    let hall = scene(
        "scenes/hall.json",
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
    // The route names a trigger only the test's own label list defines, so a
    // missing one becomes a UUID no scene has.
    let route = crate::scene_fixture::route(
        &route,
        "playtests/connected.json",
        &[
            ("scenes/room.json", &["exit"]),
            ("scenes/hall.json", &["start", "pad", "door", trigger]),
        ],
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
    let lever = crate::scene_fixture::object("scenes/hall.json", "lever");
    assert!(
        problems[0].message.contains(&format!(
            "object {lever}, which is not found in any reachable scene \
             (searched scenes/hall.json, scenes/room.json)"
        )),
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

#[test]
fn an_older_manifest_names_the_upgrade_command() {
    let manifest = r#"{"version": 1, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Test", "scene": "scenes/room.json"}"#;
    let root = project(&[
        (MANIFEST_FILE, manifest),
        ("scenes/room.json", &scene("scenes/room.json", "")),
    ]);
    let problems = errors(root.path());
    assert_eq!(problems[0].kind, ProblemKind::OlderVersion);
    assert_eq!(problems[0].field, "/version");
    assert!(problems[0].message.contains(crate::kinds::UPGRADE_COMMAND));
}

#[test]
fn warns_about_referenced_files_without_provenance() {
    use crate::identity::files::{self, IsoDate, Licence, Provenance};
    let materials = r#"{"kind": "steelgum.surface-materials", "version": 2, "materials": [
        {"id": "brick", "uuid": "01a2421a-2bcd-7f3c-b60b-49c1773f6c21", "name": "Brick", "roughness": 1,
         "textures": {"base_color": "01a2421a-2bcd-7f3c-b60b-49c1773f6c11"},
         "uv": {"projection": "world_box", "tile_size": 2}}]}"#;
    let sidecar = r#"{"kind": "steelgum.file-identity", "version": 1, "uuid": "01a2421a-2bcd-7f3c-b60b-49c1773f6c11"}"#;
    let room = scene("scenes/room.json", FLOOR);
    let folder = project(&[
        (MANIFEST_FILE, MANIFEST),
        ("scenes/room.json", &room),
        (MATERIALS_FILE, materials),
        ("textures/brick.png.uid", sidecar),
        ("textures/unused.png", "png"),
    ]);
    let root = folder.path();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend(64_u32.to_be_bytes());
    png.extend(64_u32.to_be_bytes());
    png.extend([8, 2, 0, 0, 0]);
    std::fs::write(root.join("textures/brick.png"), png).expect("texture");
    files::identify(root, Path::new("textures/unused.png")).expect("adopted file");

    let report = check_project(root);
    assert!(report.valid, "{:?}", report.errors);
    let warned: Vec<_> = report
        .warnings
        .iter()
        .filter(|problem| problem.kind == ProblemKind::NoProvenance)
        .map(|problem| problem.file.clone())
        .collect();
    assert_eq!(warned, [PathBuf::from("textures/brick.png.uid")]);

    let provenance = Provenance {
        source: "made in house".into(),
        author: "Test".into(),
        licence: Licence::parse("CC0-1.0").expect("licence"),
        purchase: None,
        imported: IsoDate::parse("2026-12-05").expect("date"),
    };
    files::set_provenance(root, Path::new("textures/brick.png"), provenance).expect("provenance");
    let report = check_project(root);
    assert!(report.valid, "{:?}", report.errors);
    assert!(
        report
            .warnings
            .iter()
            .all(|problem| problem.kind != ProblemKind::NoProvenance),
        "{:?}",
        report.warnings
    );
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::Scene;

fn request(kind: IdKind, scene: Option<&str>, from: &str, to: &str) -> RenameRequest {
    RenameRequest {
        kind,
        scene: scene.map(PathBuf::from),
        from: from.into(),
        to: to.into(),
        expected: BTreeMap::new(),
        dry_run: false,
        allow_code_references: false,
    }
}

fn read(root: &Path, path: &str) -> String {
    std::fs::read_to_string(root.join(path)).unwrap()
}

#[test]
fn a_dry_run_plans_the_rename_and_the_write_matches_it() {
    let folder = fixture();
    let root = folder.path();
    let mut rename = request(
        IdKind::Object,
        Some("scenes/room.json"),
        "door",
        "front-door",
    );
    rename.dry_run = true;
    let plan = rename_id(root, &rename).unwrap();
    assert!(!plan.written);
    assert_eq!(
        read(root, "scenes/room.json"),
        ROOM,
        "a dry run writes nothing"
    );
    let files: Vec<_> = plan
        .files
        .iter()
        .map(|change| change.file.clone())
        .collect();
    assert_eq!(
        files,
        [
            PathBuf::from("playtests/door.json"),
            "scenes/room.json".into(),
            "steelgum.json".into()
        ]
    );
    assert_eq!(
        plan.untyped.len(),
        3,
        "untyped matches are reported, not changed"
    );

    rename.dry_run = false;
    rename.expected = plan
        .files
        .iter()
        .map(|change| (change.file.clone(), change.sha256_before.clone()))
        .collect();
    let written = rename_id(root, &rename).unwrap();
    assert!(written.written);
    for change in &plan.files {
        let path = change.file.to_str().unwrap();
        assert_eq!(read(root, path), change.after);
    }
    // Only the references changed: the rest of each file keeps its text.
    let room = read(root, "scenes/room.json");
    assert_eq!(room.replace("\"front-door\"", "\"door\""), ROOM);
    let manifest = read(root, "steelgum.json");
    assert_eq!(manifest.replace("\"front-door\"", "\"door\""), MANIFEST);
    assert_eq!(
        read(root, "scenes/shed.json"),
        SHED,
        "the shed's door is another object"
    );
    assert_eq!(read(root, "data/loot.json"), LOOT);
    assert!(read(root, "playtests/door.json").contains(r#""target": "door""#));

    let report = find(root, "front-door");
    assert_eq!(report.definitions.len(), 1);
    assert_eq!(report.references.len(), 5);
}

#[test]
fn renames_structure_keys_arrivals_and_groups() {
    let folder = fixture();
    let root = folder.path();
    let beam = request(IdKind::Object, Some("scenes/room.json"), "beam", "ridge");
    rename_id(root, &beam).unwrap();
    let room = Scene::from_json(&read(root, "scenes/room.json")).unwrap();
    let structure = room.group("shack").unwrap().structure.as_ref().unwrap();
    assert_eq!(structure.densities.get("ridge"), Some(&800.));
    assert!(
        room.group("shack")
            .unwrap()
            .members
            .contains(&"ridge".into())
    );

    let arrive = request(IdKind::Object, Some("scenes/yard.json"), "arrive", "gate");
    let plan = rename_id(root, &arrive).unwrap();
    assert_eq!(plan.files.len(), 2, "the yard and the room's exit");
    assert!(read(root, "scenes/room.json").contains(r#""arrival": "gate""#));

    let group = request(IdKind::Object, Some("scenes/room.json"), "shack", "hut");
    rename_id(root, &group).unwrap();
    let room = Scene::from_json(&read(root, "scenes/room.json")).unwrap();
    assert!(room.group("site").unwrap().members.contains(&"hut".into()));
}

#[test]
fn renames_a_material_everywhere() {
    let folder = fixture();
    let root = folder.path();
    let plan = rename_id(root, &request(IdKind::Material, None, "brick", "clay")).unwrap();
    assert_eq!(plan.files.len(), 2);
    assert!(read(root, "materials.json").contains(r#""id": "clay""#));
    assert!(read(root, "scenes/room.json").contains(r#""material": "clay""#));
}

#[test]
fn refuses_unsafe_renames_without_writing() {
    let folder = fixture();
    let root = folder.path();
    let room = Some("scenes/room.json");
    let error = |rename: RenameRequest| rename_id(root, &rename).unwrap_err().to_string();

    assert!(error(request(IdKind::Object, room, "door", "plate")).contains("already"));
    assert!(error(request(IdKind::Object, room, "door", "Door")).contains("not a stable ID"));
    assert!(error(request(IdKind::Object, room, "nothing", "x")).contains("defines no"));
    let ambiguous = error(request(IdKind::Object, None, "door", "x"));
    assert!(
        ambiguous.contains("several scenes") && ambiguous.contains("scenes/shed.json"),
        "{ambiguous}"
    );
    assert!(error(request(IdKind::InputAction, None, "fire", "shoot")).contains("not supported"));

    let mut stale = request(IdKind::Object, room, "door", "front-door");
    stale.expected = [("scenes/room.json".into(), "0".repeat(64))].into();
    assert!(error(stale).contains("changed since it was read"));

    // An editor-only entry covers every scene, so it cannot follow one scene's rename.
    let shed = SHED.replace(r#""id": "door""#, r#""id": "spawn""#);
    std::fs::write(root.join("scenes/shed.json"), shed).unwrap();
    assert!(error(request(IdKind::Object, room, "spawn", "start")).contains("every scene"));

    std::fs::write(root.join("data/loot.json"), "{").unwrap();
    assert!(
        error(request(IdKind::Object, room, "door", "front-door")).contains("could not be loaded")
    );

    assert_eq!(read(root, "scenes/room.json"), ROOM);
    assert_eq!(read(root, "steelgum.json"), MANIFEST);
}

/// A route that starts in the room and crosses its exit into the yard, where
/// its trigger and door are.
const CONNECTED: &str = r#"{"scene": "scenes/room.json", "expected_trigger": "lever", "expected_door": "gate",
  "expected_transitions": [{"from": "scenes/room.json", "exit": "exit", "to": "scenes/yard.json", "arrival": "arrive"}],
  "steps": [{"forward": 1, "ticks": 10}]}
"#;

fn connected() -> tempfile::TempDir {
    let folder = fixture();
    let root = folder.path();
    let yard = YARD.replace(
        "\n]}",
        r#",
  {"id": "gate", "center": [3, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true},
  {"id": "lever", "center": [1, 0.05, 0], "size": [1, 0.1, 1], "color": [9, 9, 9], "solid": false,
   "behavior": {"kind": "open_door_on_enter", "target": "gate", "lift": 2}}
]}"#,
    );
    std::fs::write(root.join("scenes/yard.json"), yard).unwrap();
    std::fs::write(root.join("playtests/connected.json"), CONNECTED).unwrap();
    folder
}

fn pointers<'a>(references: impl IntoIterator<Item = &'a Reference>) -> Vec<(PathBuf, String)> {
    let mut found: Vec<_> = references
        .into_iter()
        .map(|reference| (reference.file.clone(), reference.pointer.clone()))
        .collect();
    found.sort();
    found
}

#[test]
fn renames_an_object_a_route_reaches_through_a_transition() {
    let folder = connected();
    let root = folder.path();
    let found = find(root, "gate");
    let mut rename = request(IdKind::Object, None, "gate", "yard-gate");
    rename.dry_run = true;
    let plan = rename_id(root, &rename).unwrap();
    assert_eq!(
        plan.scene.as_deref(),
        Some(Path::new("scenes/yard.json")),
        "the only scene that defines it"
    );
    let planned = pointers(
        plan.files
            .iter()
            .flat_map(|file| file.changes.iter().map(|change| &change.reference)),
    );
    assert_eq!(
        planned,
        pointers(found.definitions.iter().chain(&found.references)),
        "a rename changes exactly what find_references lists"
    );
    assert!(planned.contains(&("playtests/connected.json".into(), "/expected_door".into())));
    let change = &plan.files[0].changes[0];
    assert_eq!(
        (change.old.as_str(), change.new.as_str()),
        ("gate", "yard-gate")
    );

    rename.dry_run = false;
    rename_id(root, &rename).unwrap();
    assert!(read(root, "playtests/connected.json").contains(r#""expected_door": "yard-gate""#));
}

#[test]
fn types_transition_exits_and_arrivals_in_their_scenes() {
    let folder = connected();
    let root = folder.path();
    let arrive = find(root, "arrive");
    let arrival = arrive
        .references
        .iter()
        .find(|reference| reference.kind == RefKind::PlaytestArrival)
        .unwrap();
    assert_eq!(arrival.pointer, "/expected_transitions/0/arrival");
    assert_eq!(arrival.scenes, [Path::new("scenes/yard.json")]);
    assert!(arrive.untyped.is_empty(), "{:?}", arrive.untyped);
    let exit = find(root, "exit");
    assert!(exit.references.iter().any(|reference| {
        reference.kind == RefKind::PlaytestExit
            && reference.scenes == [Path::new("scenes/room.json")]
    }));

    let plan = rename_id(root, &request(IdKind::Object, None, "arrive", "landing")).unwrap();
    assert_eq!(
        plan.files.len(),
        3,
        "the yard, the room's exit and the route"
    );
    let route = read(root, "playtests/connected.json");
    assert!(route.contains(r#""arrival": "landing""#));
}

#[test]
fn refuses_a_route_object_two_reachable_scenes_define() {
    let folder = fixture();
    let root = folder.path();
    let yard = YARD.replace(r#""id": "arrive""#, r#""id": "door""#);
    std::fs::write(root.join("scenes/yard.json"), yard).unwrap();
    let room = ROOM.replace(r#""arrival": "arrive""#, r#""arrival": "door""#);
    std::fs::write(root.join("scenes/room.json"), &room).unwrap();
    let rename = request(IdKind::Object, Some("scenes/room.json"), "door", "x");
    let error = rename_id(root, &rename).unwrap_err().to_string();
    assert!(error.contains("every scene the route reaches"), "{error}");
    assert_eq!(read(root, "scenes/room.json"), room);
}

#[test]
fn game_code_literals_warn_and_block_a_write_unless_allowed() {
    let folder = fixture();
    let root = folder.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    let code = "fn main() {\n    let door = \"door\";\n}\n";
    std::fs::write(root.join("src/main.rs"), code).unwrap();
    let found = find(root, "door");
    assert_eq!(found.code.len(), 1);
    assert_eq!(found.code[0].file, Path::new("src/main.rs"));
    assert_eq!(found.code[0].line, 2);
    assert_eq!(found.searched.code, [Path::new("src/main.rs")]);

    let mut rename = request(
        IdKind::Object,
        Some("scenes/room.json"),
        "door",
        "front-door",
    );
    rename.dry_run = true;
    let plan = rename_id(root, &rename).unwrap();
    assert_eq!(plan.code, found.code, "a dry run reports the code");
    rename.dry_run = false;
    let error = rename_id(root, &rename).unwrap_err().to_string();
    assert!(
        error.contains("src/main.rs:2") && error.contains("port"),
        "{error}"
    );
    assert_eq!(read(root, "scenes/room.json"), ROOM);
    rename.allow_code_references = true;
    assert!(rename_id(root, &rename).unwrap().written);
    assert_eq!(read(root, "src/main.rs"), code, "code is never changed");
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::*;
use crate::Scene;

fn request(kind: IdKind, scene: Option<&str>, from: &str, to: &str) -> RenameRequest {
    RenameRequest {
        kind,
        scenes: match scene {
            Some(scene) => RenameScenes::Listed([PathBuf::from(scene)].into()),
            None => RenameScenes::Inferred,
        },
        from: from.into(),
        to: to.into(),
        expected: BTreeMap::new(),
        dry_run: false,
        allow_code_references: false,
        verbose: false,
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
    let room = scene("scenes/room.json");
    assert_eq!(
        read(root, "scenes/room.json"),
        room,
        "a dry run writes nothing"
    );
    let files: Vec<_> = plan
        .files
        .iter()
        .map(|change| change.file.clone())
        .collect();
    // The route stores the door's UUID, so a rename leaves it alone.
    assert_eq!(
        files,
        [PathBuf::from("scenes/room.json"), "steelgum.json".into()]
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
    // Only the label and references by label changed: references inside
    // the scene store the door's UUID, and the rest keeps its text.
    let renamed = read(root, "scenes/room.json");
    assert_eq!(renamed.replace("\"front-door\"", "\"door\""), room);
    let manifest = read(root, "steelgum.json");
    assert_eq!(manifest.replace("\"front-door\"", "\"door\""), MANIFEST);
    assert_eq!(
        read(root, "scenes/shed.json"),
        scene("scenes/shed.json"),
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
    let ridge = room.uuid_of("ridge").unwrap();
    let structure = room.group("shack").unwrap().structure.as_ref().unwrap();
    assert_eq!(structure.densities.get(&ridge), Some(&800.));
    assert!(room.member_labels("shack").contains(&"ridge"));

    let arrive = request(IdKind::Object, Some("scenes/yard.json"), "arrive", "gate");
    let plan = rename_id(root, &arrive).unwrap();
    assert_eq!(
        plan.files.len(),
        1,
        "the room's exit stores the arrival's UUID"
    );
    let yard = Scene::from_json(&read(root, "scenes/yard.json")).unwrap();
    let gate = yard.object("gate").unwrap().uuid;
    assert!(read(root, "scenes/room.json").contains(&format!(r#""arrival": "{gate}""#)));

    let group = request(IdKind::Object, Some("scenes/room.json"), "shack", "hut");
    rename_id(root, &group).unwrap();
    let room = Scene::from_json(&read(root, "scenes/room.json")).unwrap();
    assert!(room.member_labels("site").contains(&"hut"));
}

#[test]
fn renames_a_material_everywhere() {
    let folder = fixture();
    let root = folder.path();
    let before = read(root, "scenes/room.json");
    let plan = rename_id(root, &request(IdKind::Material, None, "brick", "clay")).unwrap();
    assert_eq!(plan.files.len(), 1, "scenes store the material's UUID");
    assert!(read(root, "materials.json").contains(r#""id": "clay""#));
    assert_eq!(read(root, "scenes/room.json"), before);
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
    let shed = crate::scene_fixture::upgrade(
        &SHED.replace(r#""id": "door""#, r#""id": "spawn""#),
        "scenes/shed.json",
    );
    std::fs::write(root.join("scenes/shed.json"), shed).unwrap();
    assert!(error(request(IdKind::Object, room, "spawn", "start")).contains("every scene"));

    std::fs::write(root.join("data/loot.json"), "{").unwrap();
    assert!(
        error(request(IdKind::Object, room, "door", "front-door")).contains("could not be loaded")
    );

    assert_eq!(read(root, "scenes/room.json"), scene("scenes/room.json"));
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
    let route = crate::scene_fixture::route_among(
        CONNECTED,
        "playtests/connected.json",
        &[("scenes/room.json", ROOM), ("scenes/yard.json", &yard)],
    );
    let yard = crate::scene_fixture::upgrade(&yard, "scenes/yard.json");
    std::fs::write(root.join("scenes/yard.json"), yard).unwrap();
    std::fs::write(root.join("playtests/connected.json"), route).unwrap();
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
        plan.scenes,
        [Path::new("scenes/yard.json")],
        "the only scene that defines it"
    );
    let planned = pointers(
        plan.files
            .iter()
            .flat_map(|file| file.changes.iter().map(|change| &change.reference)),
    );
    assert_eq!(
        planned,
        pointers(
            found.definitions.iter().chain(
                found
                    .references
                    .iter()
                    .filter(|reference| reference.uuid.is_none())
            )
        ),
        "a rename changes what find_references lists, except references that store the UUID"
    );
    // The route stores the gate's UUID, so a rename leaves it alone.
    assert!(!planned.contains(&("playtests/connected.json".into(), "/expected_door".into())));
    let change = &plan.files[0].changes[0];
    assert_eq!(
        (change.old.as_str(), change.new.as_str()),
        ("gate", "yard-gate")
    );

    let route = read(root, "playtests/connected.json");
    rename.dry_run = false;
    rename_id(root, &rename).unwrap();
    assert_eq!(read(root, "playtests/connected.json"), route);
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
        1,
        "the yard; the room's exit and the route store the arrival's UUID"
    );
}

#[test]
fn renames_a_route_object_two_reachable_scenes_define() {
    let folder = fixture();
    let root = folder.path();
    let yard = crate::scene_fixture::upgrade(
        &YARD.replace(r#""id": "arrive""#, r#""id": "door""#),
        "scenes/yard.json",
    );
    std::fs::write(root.join("scenes/yard.json"), yard).unwrap();
    let room = crate::scene_fixture::upgrade(
        &ROOM.replace(r#""arrival": "arrive""#, r#""arrival": "door""#),
        "scenes/room.json",
    );
    std::fs::write(root.join("scenes/room.json"), &room).unwrap();
    let route = read(root, "playtests/door.json");
    // The route stores the room door's UUID, so the yard's door of the same
    // label shares nothing with it, and the route is left alone.
    let rename = request(IdKind::Object, Some("scenes/room.json"), "door", "x");
    rename_id(root, &rename).unwrap();
    assert!(read(root, "scenes/room.json").contains(r#""id": "x""#));
    assert_eq!(read(root, "playtests/door.json"), route);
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
    assert_eq!(found.searched.code.count, 1);
    assert_eq!(found.searched.code.matched, [Path::new("src/main.rs")]);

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
    assert_eq!(read(root, "scenes/room.json"), scene("scenes/room.json"));
    rename.allow_code_references = true;
    assert!(rename_id(root, &rename).unwrap().written);
    assert_eq!(read(root, "src/main.rs"), code, "code is never changed");
}

#[test]
fn a_shared_entry_refusal_names_every_scene_that_defines_the_id() {
    let folder = fixture();
    let root = folder.path();
    let shed = crate::scene_fixture::upgrade(
        &SHED.replace(r#""id": "door""#, r#""id": "spawn""#),
        "scenes/shed.json",
    );
    std::fs::write(root.join("scenes/shed.json"), shed).unwrap();
    let yard = crate::scene_fixture::upgrade(
        &YARD.replace(
            "\n]}",
            r#",
  {"id": "spawn", "center": [2, 0.5, 0], "size": [1, 1, 1], "color": [9, 9, 9], "solid": false}
]}"#,
        ),
        "scenes/yard.json",
    );
    std::fs::write(root.join("scenes/yard.json"), yard).unwrap();
    let rename = request(IdKind::Object, Some("scenes/room.json"), "spawn", "start");
    let error = rename_id(root, &rename).unwrap_err().to_string();
    assert!(
        error.contains("scenes/room.json, scenes/shed.json, scenes/yard.json"),
        "every defining scene: {error}"
    );
    assert!(
        error.contains("for scenes/shed.json, scenes/yard.json too"),
        "{error}"
    );
    assert_eq!(read(root, "scenes/room.json"), scene("scenes/room.json"));
}

#[test]
fn renames_an_id_in_several_scenes_in_one_edit() {
    let folder = fixture();
    let root = folder.path();
    let shed = crate::scene_fixture::upgrade(
        &SHED.replace(r#""id": "door""#, r#""id": "spawn""#),
        "scenes/shed.json",
    );
    std::fs::write(root.join("scenes/shed.json"), &shed).unwrap();

    let mut all = request(IdKind::Object, None, "spawn", "start");
    all.scenes = RenameScenes::All;
    all.dry_run = true;
    let plan = rename_id(root, &all).unwrap();
    assert_eq!(
        plan.scenes,
        [Path::new("scenes/room.json"), Path::new("scenes/shed.json")]
    );
    let files: Vec<_> = plan
        .files
        .iter()
        .map(|change| change.file.clone())
        .collect();
    assert_eq!(
        files,
        [
            PathBuf::from("scenes/room.json"),
            "scenes/shed.json".into(),
            "steelgum.json".into()
        ]
    );
    let mut listed = all.clone();
    listed.scenes = RenameScenes::Listed(
        [
            PathBuf::from("scenes/room.json"),
            PathBuf::from("scenes/shed.json"),
        ]
        .into(),
    );
    let same = rename_id(root, &listed).unwrap();
    let fingerprints = |plan: &RenamePlan| -> Vec<(PathBuf, String)> {
        (plan.files.iter())
            .map(|change| (change.file.clone(), change.sha256_after.clone()))
            .collect()
    };
    assert_eq!(fingerprints(&same), fingerprints(&plan));

    all.dry_run = false;
    all.expected = (plan.files.iter())
        .map(|change| (change.file.clone(), change.sha256_before.clone()))
        .collect();
    let written = rename_id(root, &all).unwrap();
    assert!(written.written);
    for change in &plan.files {
        assert_eq!(read(root, change.file.to_str().unwrap()), change.after);
    }
    assert_eq!(
        read(root, "scenes/shed.json"),
        shed.replace("spawn", "start")
    );
    let manifest = read(root, "steelgum.json");
    assert!(
        manifest.contains(r#""editor_only_objects": ["start"]"#),
        "{manifest}"
    );
    let gone = find(root, "spawn");
    assert!(gone.definitions.is_empty() && gone.references.is_empty());
    assert_eq!(find(root, "start").definitions.len(), 2);

    // A listed scene must define the ID.
    let mut missing = request(IdKind::Object, None, "start", "begin");
    missing.scenes = RenameScenes::Listed(
        [
            PathBuf::from("scenes/room.json"),
            PathBuf::from("scenes/yard.json"),
        ]
        .into(),
    );
    let error = rename_id(root, &missing).unwrap_err().to_string();
    assert!(error.contains("scenes/yard.json defines no"), "{error}");
    let mut material = request(IdKind::Material, None, "brick", "clay");
    material.scenes = RenameScenes::All;
    assert!(
        rename_id(root, &material).is_err(),
        "materials take no scenes"
    );
}

#[test]
fn rename_scenes_read_a_list_or_all() {
    let parse = |value: serde_json::Value| serde_json::from_value::<RenameScenes>(value);
    assert_eq!(parse(serde_json::json!("all")).unwrap(), RenameScenes::All);
    assert_eq!(
        parse(serde_json::json!(["scenes/b.json", "scenes/a.json"])).unwrap(),
        RenameScenes::Listed(
            [
                PathBuf::from("scenes/a.json"),
                PathBuf::from("scenes/b.json")
            ]
            .into()
        )
    );
    assert!(parse(serde_json::json!([])).is_err());
    assert!(parse(serde_json::json!("every")).is_err());
    assert!(parse(serde_json::json!(["a.json", "a.json"])).is_err());
    let request: RenameRequest =
        serde_json::from_value(serde_json::json!({"kind": "object", "from": "a", "to": "b"}))
            .unwrap();
    assert_eq!(request.scenes, RenameScenes::Inferred);
}

#[test]
fn searched_code_lists_matches_and_all_files_only_when_verbose() {
    let folder = fixture();
    let root = folder.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/main.rs"), "let a = \"door\";\n").unwrap();
    std::fs::write(root.join("src/other.rs"), "let b = 1;\n").unwrap();
    let compact = find(root, "door").searched.code;
    assert_eq!(compact.count, 2);
    assert_eq!(compact.matched, [Path::new("src/main.rs")]);
    assert_eq!(compact.files, None);
    let json = serde_json::to_value(&compact).unwrap();
    assert!(json.get("files").is_none(), "{json}");

    let verbose = Query {
        id: "door".into(),
        verbose: true,
        ..Query::default()
    };
    let full = find_references(root, &verbose).unwrap().searched.code;
    assert_eq!(
        full.files,
        Some(vec![PathBuf::from("src/main.rs"), "src/other.rs".into()])
    );
}

#[test]
fn a_uuid_renames_its_one_record_and_keeps_its_uuid() {
    let folder = fixture();
    let root = folder.path();
    let shed = crate::scene_fixture::object("scenes/shed.json", "door");
    let room = read(root, "scenes/room.json");
    let plan = rename_id(
        root,
        &request(IdKind::Object, None, &shed.to_string(), "hatch"),
    )
    .unwrap();
    assert_eq!(plan.from, "door");
    assert_eq!(plan.scenes, [PathBuf::from("scenes/shed.json")]);
    let records: Vec<_> = (plan.records.iter())
        .map(|record| (record.file.clone(), record.uuid))
        .collect();
    assert_eq!(records, [(PathBuf::from("scenes/shed.json"), Some(shed))]);
    // A label edit: one field in one file.
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].changes.len(), 1);
    assert_eq!(read(root, "scenes/room.json"), room);
    let renamed = Scene::from_json(&read(root, "scenes/shed.json")).unwrap();
    assert_eq!(renamed.object("hatch").unwrap().uuid, shed);
    let shown = serde_json::to_value(&plan).unwrap();
    assert_eq!(shown["records"][0]["uuid"], shed.to_string());

    let mut everywhere = request(IdKind::Object, None, &shed.to_string(), "gate");
    everywhere.scenes = RenameScenes::All;
    let refused = rename_id(root, &everywhere).unwrap_err().to_string();
    assert!(refused.contains("names one record"), "{refused}");
    let material = rename_id(
        root,
        &request(IdKind::Material, None, &shed.to_string(), "gate"),
    )
    .unwrap_err()
    .to_string();
    assert!(material.contains("not a surface material"), "{material}");
}

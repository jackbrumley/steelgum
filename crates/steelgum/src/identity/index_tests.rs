use std::path::Path;

use super::*;
use crate::references::RefKind;

const MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Fixture",
  "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
  "runner": null,
  "assets": null,
  "screen_actions": [{"id": "play", "label": "Play"}],
  "screens": [{"id": "options", "uuid": "01900000-0000-7000-8000-000000000051", "title": "Options",
    "buttons": [{"id": "primary", "uuid": "01900000-0000-7000-8000-0000000000b1", "label": "Go", "action": "play"}]}],
  "input": {
    "contexts": [{"id": "on-foot", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "On foot"}],
    "actions": [{"id": "fire", "uuid": "01900000-0000-7000-8000-0000000000a1", "label": "Fire", "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["MouseLeft"], "mode": "hold"}]
  },
  "game": {"id": "test", "kinds": [{"id": "test.loot", "version": 1}]},
  "data_documents": [{"id": "loot", "label": "Loot", "path": "data/loot.json", "kind": "test.loot"}]
}
"#;

const ROOM: &str = r#"{"version": 5, "objects": [
  {"id": "door", "center": [5, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true, "material": "brick"},
  {"id": "spawn", "center": [0, 0.5, 5], "size": [1, 1, 1], "color": [9, 9, 9], "solid": false}
]}
"#;

const YARD: &str = r#"{"version": 1, "objects": [
  {"id": "door", "center": [3, 1, 0], "size": [1, 2, 0.2], "color": [9, 9, 9], "solid": true}
]}
"#;

const MATERIALS: &str = r#"{"kind": "steelgum.surface-materials", "version": 2, "materials": [
  {"id": "brick", "uuid": "30f858db-dcad-5a8a-aec3-e179068ee717", "name": "Brick", "roughness": 0.5,
   "textures": {"base_color": "01a2421a-2bcd-7f3c-b60b-49c1773f6c62"},
   "uv": {"projection": "world_box", "tile_size": 1}}
]}
"#;

const BRICK_SIDECAR: &str = r#"{"kind": "steelgum.file-identity", "version": 1,
  "uuid": "01a2421a-2bcd-7f3c-b60b-49c1773f6c62"}
"#;

fn fixture() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let room = crate::scene_fixture::upgrade(ROOM, "scenes/room.json");
    let yard = crate::scene_fixture::upgrade(YARD, "scenes/yard.json");
    for (path, text) in [
        ("steelgum.json", MANIFEST),
        ("scenes/room.json", &room),
        ("scenes/yard.json", &yard),
        // The material UUID is the one the scene migration derives from `brick`.
        ("materials.json", MATERIALS),
        ("textures/brick.png", "not really a PNG"),
        ("textures/brick.png.uid", BRICK_SIDECAR),
        ("textures/unused.png", "not really a PNG"),
        ("data/loot.json", "{}"),
    ] {
        let path = folder.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    folder
}

fn load() -> (tempfile::TempDir, ProjectIndex) {
    let folder = fixture();
    let index = ProjectIndex::load(folder.path()).unwrap();
    assert_eq!(index.problems(), [], "the fixture loads cleanly");
    (folder, index)
}

fn label(text: &str) -> Lookup {
    Lookup::Label(text.into())
}

#[test]
fn records_and_keys_follow_the_identity_plan() {
    let with_uuid = [
        IdKind::Object,
        IdKind::Material,
        IdKind::Scene,
        IdKind::Asset,
        IdKind::InputAction,
        IdKind::InputContext,
        IdKind::Screen,
    ];
    let keys = [
        IdKind::ScreenAction,
        IdKind::HudValue,
        IdKind::ObjectProperty,
        IdKind::GameSetting,
        IdKind::GameplayRole,
        IdKind::DataDocument,
    ];
    for kind in with_uuid {
        assert!(kind_identity(kind).has_uuid(), "{kind:?}");
    }
    for kind in keys {
        assert_eq!(kind_identity(kind).storage, UuidStorage::Key, "{kind:?}");
    }
    assert_eq!(kind_identity(IdKind::Scene).storage, UuidStorage::File);
    assert_eq!(kind_identity(IdKind::Asset).storage, UuidStorage::Sidecar);
    assert_eq!(
        kind_identity(IdKind::PreviewModel).storage,
        UuidStorage::File
    );
    assert_eq!(kind_identity(IdKind::Object).scope, LabelScope::Scene);
    assert_eq!(kind_identity(IdKind::GameplayRole).scope, LabelScope::Scene);
    assert_eq!(kind_identity(IdKind::Material).scope, LabelScope::Project);
}

#[test]
fn indexes_records_with_their_files_and_scenes() {
    let (_folder, index) = load();
    let door = index
        .resolve(
            &label("door"),
            IdKind::Object,
            Some(Path::new("scenes/room.json")),
        )
        .unwrap();
    assert_eq!(door.file, Path::new("scenes/room.json"));
    assert_eq!(door.pointer, "/objects/0/id");
    assert_eq!(door.scene.as_deref(), Some(Path::new("scenes/room.json")));
    assert_eq!(
        door.uuid,
        Some(crate::scene_fixture::object("scenes/room.json", "door"))
    );
    let brick = index
        .resolve(&label("brick"), IdKind::Material, None)
        .unwrap();
    assert_eq!(brick.file, Path::new("materials.json"));
    assert_eq!(brick.scene, None);
    for (text, kind) in [
        ("fire", IdKind::InputAction),
        ("on-foot", IdKind::InputContext),
        ("options", IdKind::Screen),
        ("play", IdKind::ScreenAction),
        ("loot", IdKind::DataDocument),
    ] {
        let record = index.resolve(&label(text), kind, None).unwrap();
        assert_eq!(record.file, Path::new("steelgum.json"), "{text}");
    }
    assert!(
        index
            .references()
            .iter()
            .all(|reference| !reference.kind.is_definition())
    );
    assert!(index.references().iter().any(|reference| {
        reference.kind == RefKind::MaterialAssignment && reference.id == "brick"
    }));
}

#[test]
fn scene_files_and_referenced_files_are_records() {
    let (_folder, index) = load();
    for (path, kind) in [
        ("scenes/room.json", IdKind::Scene),
        ("scenes/yard.json", IdKind::Scene),
        ("textures/brick.png", IdKind::Asset),
    ] {
        let record = index.resolve(&label(path), kind, None).unwrap();
        assert_eq!(record.file, Path::new(path));
        assert_eq!(record.pointer, "");
    }
    // A file nothing references, and a data document path, which is a
    // location rather than a reference, are not records.
    for path in ["textures/unused.png", "data/loot.json"] {
        assert!(matches!(
            index.resolve(&label(path), IdKind::Asset, None),
            Err(ResolveError::UnknownLabel { .. })
        ));
    }
}

#[test]
fn a_label_in_several_scenes_needs_the_scene() {
    let (_folder, index) = load();
    let Err(ResolveError::Ambiguous { candidates, .. }) =
        index.resolve(&label("door"), IdKind::Object, None)
    else {
        panic!("door is in two scenes");
    };
    let files: Vec<_> = candidates
        .iter()
        .map(|record| record.file.clone())
        .collect();
    assert_eq!(
        files,
        [Path::new("scenes/room.json"), Path::new("scenes/yard.json")]
    );
    let yard = index
        .resolve(
            &label("door"),
            IdKind::Object,
            Some(Path::new("scenes/yard.json")),
        )
        .unwrap();
    assert_eq!(yard.file, Path::new("scenes/yard.json"));
    let spawn = index
        .resolve(&label("spawn"), IdKind::Object, None)
        .unwrap();
    assert_eq!(spawn.file, Path::new("scenes/room.json"));
}

#[test]
fn unknown_labels_name_the_space_searched() {
    let (_folder, index) = load();
    let room = Some(Path::new("scenes/room.json"));
    let missing = index.resolve(&label("gate"), IdKind::Object, room);
    assert_eq!(
        missing,
        Err(ResolveError::UnknownLabel {
            label: "gate".into(),
            kind: IdKind::Object,
            searched: "scenes/room.json".into(),
        })
    );
    // A label of another kind does not match.
    assert!(matches!(
        index.resolve(&label("brick"), IdKind::Object, None),
        Err(ResolveError::UnknownLabel { .. })
    ));
}

#[test]
fn project_wide_kinds_take_no_scene() {
    let (_folder, index) = load();
    let room = Some(Path::new("scenes/room.json"));
    assert_eq!(
        index.resolve(&label("brick"), IdKind::Material, room),
        Err(ResolveError::SceneNotAScope {
            kind: IdKind::Material
        })
    );
}

/// A definition as the typed scan reports it, with a UUID.
fn definition(
    id: &str,
    kind: RefKind,
    target: IdKind,
    scene: Option<&str>,
    uuid: Uuid,
) -> Reference {
    Reference {
        id: id.into(),
        file: scene.unwrap_or("materials.json").into(),
        pointer: "/objects/0/id".into(),
        kind,
        label: kind.label(),
        target: Some(target),
        uuid: Some(uuid),
        scenes: scene.into_iter().map(Into::into).collect(),
        key: false,
        holder: None,
    }
}

#[test]
fn resolves_uuids_and_checks_their_kind_and_scene() {
    let door_uuid = Uuid::parse("01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f").unwrap();
    let brick_uuid = Uuid::parse("7db314b7-ed9a-5565-8715-a5ccf6e20b00").unwrap();
    let door = definition(
        "door",
        RefKind::ObjectDefinition,
        IdKind::Object,
        Some("scenes/room.json"),
        door_uuid,
    );
    let brick = definition(
        "brick",
        RefKind::MaterialDefinition,
        IdKind::Material,
        None,
        brick_uuid,
    );
    let index = ProjectIndex::from_scan(vec![door, brick], Vec::new());
    let found = index
        .resolve(&Lookup::Uuid(door_uuid), IdKind::Object, None)
        .unwrap();
    assert_eq!(found.label, "door");
    let room = Some(Path::new("scenes/room.json"));
    assert!(
        index
            .resolve(&Lookup::Uuid(door_uuid), IdKind::Object, room)
            .is_ok()
    );
    assert_eq!(
        index.resolve(&Lookup::Uuid(door_uuid), IdKind::Material, None),
        Err(ResolveError::WrongKind {
            uuid: door_uuid,
            expected: IdKind::Material,
            found: IdKind::Object,
        })
    );
    let yard = Path::new("scenes/yard.json");
    assert_eq!(
        index.resolve(&Lookup::Uuid(door_uuid), IdKind::Object, Some(yard)),
        Err(ResolveError::OutsideScene {
            uuid: door_uuid,
            scene: yard.to_owned(),
            found: Some("scenes/room.json".into()),
        })
    );
    let unknown = Uuid::mint();
    assert_eq!(
        index.resolve(&Lookup::Uuid(unknown), IdKind::Object, None),
        Err(ResolveError::UnknownUuid(unknown))
    );
}

#[test]
fn ambiguity_messages_list_each_candidate_with_its_uuid() {
    let first = Uuid::parse("01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f").unwrap();
    let second = Uuid::parse("7db314b7-ed9a-5565-8715-a5ccf6e20b00").unwrap();
    let index = ProjectIndex::from_scan(
        vec![
            definition(
                "door",
                RefKind::ObjectDefinition,
                IdKind::Object,
                Some("scenes/a.json"),
                first,
            ),
            definition(
                "door",
                RefKind::ObjectDefinition,
                IdKind::Object,
                Some("scenes/b.json"),
                second,
            ),
        ],
        Vec::new(),
    );
    let message = index
        .resolve(&label("door"), IdKind::Object, None)
        .unwrap_err()
        .to_string();
    assert_eq!(
        message,
        format!(
            "\"door\" matches 2 scene object or group records: scenes/a.json ({first}), scenes/b.json ({second}). Give the scene or the UUID"
        )
    );
}

#[test]
fn materials_and_identified_files_resolve_by_uuid() {
    let (_folder, index) = load();
    let material = Uuid::parse("30f858db-dcad-5a8a-aec3-e179068ee717").unwrap();
    let texture = Uuid::parse("01a2421a-2bcd-7f3c-b60b-49c1773f6c62").unwrap();
    let brick = index
        .resolve(&Lookup::Uuid(material), IdKind::Material, None)
        .unwrap();
    assert_eq!(brick.label, "brick");
    let file = index
        .resolve(&Lookup::Uuid(texture), IdKind::Asset, None)
        .unwrap();
    assert_eq!(file.file, Path::new("textures/brick.png"));
    let reference = index
        .references()
        .iter()
        .find(|reference| reference.kind == RefKind::MaterialTexture)
        .unwrap();
    assert_eq!(
        (reference.id.as_str(), reference.uuid),
        ("textures/brick.png", Some(texture))
    );
}

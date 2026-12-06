use std::path::Path;

use super::*;
use crate::scene_edit::{SceneEdit, SceneEditError, apply_scene_edit};

const CONCRETE_PNG: &str = "01a2421a-2bcd-7f3c-b60b-49c1773f6c11";
const CONCRETE_ORM_PNG: &str = "01a2421a-2bcd-7f3c-b60b-49c1773f6c12";

static SCENE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| crate::scene_fixture::upgrade(SCENE_V3, "room.json"));
const CONCRETE: &str = "01a2421a-2bcd-7f3c-b60b-49c1773f6c21";
const PAINT: &str = "01a2421a-2bcd-7f3c-b60b-49c1773f6c22";

const LIBRARY: &str = r#"{"kind":"steelgum.surface-materials","version":2,"materials":[
  {"id":"concrete","uuid":"01a2421a-2bcd-7f3c-b60b-49c1773f6c21","name":"Concrete","roughness":1,
   "textures":{"base_color":"01a2421a-2bcd-7f3c-b60b-49c1773f6c11","orm":"01a2421a-2bcd-7f3c-b60b-49c1773f6c12"},
   "uv":{"projection":"world_box","tile_size":2}},
  {"id":"paint","uuid":"01a2421a-2bcd-7f3c-b60b-49c1773f6c22","name":"Painted steel","object_tint":true,"roughness":0.5,"metallic":1,
   "uv":{"projection":"object_box","tile_size":1}}
]}"#;

/// Authored in version 3; [`SCENE`] is it at the current version.
const SCENE_V3: &str = "{\"version\":3,\"objects\":[\n  {\"id\":\"wall\",\"center\":[0,1,0],\"size\":[4,2,0.2],\"color\":[9,9,9],\"solid\":true},\n  {\"id\":\"post\",\"center\":[3,1,0],\"size\":[0.2,2,0.2],\"color\":[8,8,8],\"solid\":true}\n]}\n";

/// The 26 header bytes `png_size` reads.
fn png_header(width: u32, height: u32, depth: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([depth, 2, 0, 0, 0]);
    bytes
}

fn sidecar(uuid: &str) -> String {
    format!(r#"{{"kind": "steelgum.file-identity", "version": 1, "uuid": "{uuid}"}}"#)
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    std::fs::create_dir(root.join("textures")).unwrap();
    for (name, uuid) in [
        ("concrete.png", CONCRETE_PNG),
        ("concrete-orm.png", CONCRETE_ORM_PNG),
    ] {
        let texture = root.join("textures").join(name);
        std::fs::write(&texture, png_header(1024, 1024, 8)).unwrap();
        std::fs::write(files_sidecar(&texture), sidecar(uuid)).unwrap();
    }
    std::fs::write(root.join(MATERIALS_FILE), LIBRARY).unwrap();
    std::fs::write(root.join("room.json"), &*SCENE).unwrap();
    folder
}

fn files_sidecar(file: &Path) -> std::path::PathBuf {
    crate::identity::files::sidecar_path(file)
}

fn uuid(text: &str) -> Uuid {
    Uuid::parse(text).unwrap()
}

/// The concrete material as a tool would send it back to be saved.
fn concrete_input() -> MaterialInput {
    MaterialInput {
        uuid: Some(uuid(CONCRETE)),
        id: "concrete".into(),
        name: "Concrete".into(),
        base_color: [255; 3],
        object_tint: false,
        roughness: 1.,
        metallic: 0.,
        textures: TextureInput {
            base_color: Some(CONCRETE_PNG.into()),
            normal: None,
            orm: Some("textures/concrete-orm.png".into()),
        },
        uv: UvMapping {
            projection: UvProjection::WorldBox,
            tile_size: 2.,
        },
    }
}

fn concrete(root: &Path) -> SurfaceMaterial {
    MaterialLibrary::load(root)
        .unwrap()
        .unwrap()
        .material("concrete")
        .unwrap()
        .clone()
}

#[test]
fn loads_a_library_with_defaults_and_round_trips_it() {
    let folder = project();
    let library = MaterialLibrary::load(folder.path()).unwrap().unwrap();
    let paint = library.material("paint").unwrap();
    assert_eq!(paint.base_color, [255; 3]);
    assert!(paint.object_tint && paint.textures.is_empty());
    let concrete = library.material("concrete").unwrap();
    assert_eq!(
        concrete.uv,
        UvMapping {
            projection: UvProjection::WorldBox,
            tile_size: 2.
        }
    );
    assert_eq!(concrete.textures.base_color, Some(uuid(CONCRETE_PNG)));
    let files = library.texture_files(folder.path()).unwrap();
    assert_eq!(
        files[&uuid(CONCRETE_ORM_PNG)],
        Path::new("textures/concrete-orm.png")
    );
    let text = serde_json::to_string(&library).unwrap();
    assert_eq!(MaterialLibrary::parse(&text).unwrap(), library);
    assert!(
        MaterialLibrary::load(tempfile::tempdir().unwrap().path())
            .unwrap()
            .is_none()
    );
}

#[test]
fn rejects_bad_ids_uuids_factors_and_tiles() {
    let replace = |from: &str, to: &str| MaterialLibrary::parse(&LIBRARY.replacen(from, to, 1));
    assert!(matches!(
        replace("\"paint\"", "\"concrete\""),
        Err(MaterialError::InvalidId(id)) if id == "concrete"
    ));
    assert!(matches!(
        replace("\"paint\"", "\"Paint\""),
        Err(MaterialError::InvalidId(_))
    ));
    assert!(matches!(
        replace("6c22", "6c21"),
        Err(MaterialError::DuplicateUuid { second, .. }) if second == "paint"
    ));
    assert!(matches!(
        replace("\"metallic\":1", "\"metallic\":1.5"),
        Err(MaterialError::InvalidFactors(_))
    ));
    assert!(matches!(
        replace("\"tile_size\":2", "\"tile_size\":0"),
        Err(MaterialError::InvalidTile(_))
    ));
    assert!(matches!(
        replace(CONCRETE_PNG, "textures/concrete.png"),
        Err(MaterialError::Parse { .. })
    ));
    assert!(matches!(
        replace("\"kind\":\"steelgum.surface-materials\",\"version\":2", "\"version\":1"),
        Err(MaterialError::Version(error)) if error.problems[0].pointer == "/version"
    ));
    assert!(matches!(
        replace("\"world_box\"", "\"triplanar\""),
        Err(MaterialError::Parse { .. })
    ));
}

#[test]
fn reports_missing_unidentified_and_unsupported_textures_at_load() {
    let folder = project();
    let root = folder.path();
    let texture = root.join("textures/concrete-orm.png");
    std::fs::write(&texture, png_header(1024, 1024, 16)).unwrap();
    let error = ErrorChain(&MaterialLibrary::load(root).unwrap_err()).to_string();
    assert!(error.contains("16-bit"), "{error}");
    std::fs::write(&texture, png_header(MAX_TEXTURE_EDGE + 1, 4, 8)).unwrap();
    let error = MaterialLibrary::load(root).unwrap_err().to_string();
    assert!(error.contains("each edge"), "{error}");
    std::fs::write(&texture, b"GIF89a, not a PNG at all").unwrap();
    let error = MaterialLibrary::load(root).unwrap_err().to_string();
    assert!(error.contains("not a PNG"), "{error}");

    std::fs::remove_file(files_sidecar(&texture)).unwrap();
    let error = MaterialLibrary::load(root).unwrap_err();
    assert!(
        matches!(&error, MaterialError::UnknownTexture { role: "orm", .. }),
        "{error}"
    );
    std::fs::write(files_sidecar(&texture), sidecar(CONCRETE_ORM_PNG)).unwrap();
    std::fs::remove_file(&texture).unwrap();
    let error = ErrorChain(&MaterialLibrary::load(root).unwrap_err()).to_string();
    assert!(error.contains("orphan sidecar"), "{error}");
}

#[test]
fn the_kind_reports_texture_problems_at_their_role() {
    let folder = project();
    let root = folder.path();
    std::fs::remove_file(files_sidecar(&root.join("textures/concrete-orm.png"))).unwrap();
    let value: serde_json::Value = serde_json::from_str(LIBRARY).unwrap();
    let context = crate::kinds::KindContext {
        root,
        document: Path::new(MATERIALS_FILE),
        named_files: crate::kinds::NamedFiles::Check,
    };
    let error = crate::kinds::engine_kind::<MaterialLibrary>()
        .unwrap()
        .load(value, &context)
        .unwrap_err();
    assert_eq!(error.problems[0].pointer, "/materials/0/textures/orm");
}

#[test]
fn definitions_load_without_their_texture_files() {
    let folder = project();
    let root = folder.path();
    std::fs::remove_dir_all(root.join("textures")).unwrap();
    assert!(MaterialLibrary::load(root).is_err());
    let library = MaterialLibrary::load_definitions(root).unwrap().unwrap();
    assert!(library.material("concrete").is_some());
    std::fs::write(root.join(MATERIALS_FILE), "{").unwrap();
    assert!(matches!(
        MaterialLibrary::load_definitions(root),
        Err(MaterialError::Parse { .. })
    ));
}

#[test]
fn saves_new_and_changed_materials_and_rejects_stale_text() {
    let folder = project();
    let root = folder.path();
    let before = concrete(root);
    let mut material = concrete_input();
    material.roughness = 0.8;
    let receipt = save_material(root, Some(LIBRARY), material.clone()).unwrap();
    assert!(!receipt.created);
    let saved = concrete(root);
    assert_eq!(saved.roughness, 0.8);
    assert_eq!(saved.uuid, before.uuid, "replacing keeps the UUID");
    assert_eq!(saved.textures, before.textures);
    assert!(matches!(
        save_material(root, Some(LIBRARY), material.clone()),
        Err(MaterialError::Stale)
    ));

    material.uuid = None;
    material.id = "slab".into();
    material.textures.normal = Some("textures/missing.png".into());
    let error = save_material(root, Some(&receipt.after), material.clone()).unwrap_err();
    assert!(
        matches!(error, MaterialError::Texture { role: "normal", .. }),
        "{error}"
    );
    material.textures.normal = Some("01a2421a-2bcd-7f3c-b60b-49c1773f6c99".into());
    let error = save_material(root, Some(&receipt.after), material.clone()).unwrap_err();
    assert!(
        matches!(error, MaterialError::UnknownTexture { role: "normal", .. }),
        "{error}"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(MATERIALS_FILE)).unwrap(),
        receipt.after
    );

    // A texture named by a path without a sidecar gets one.
    let normal = root.join("textures/slab-normal.png");
    std::fs::write(&normal, png_header(512, 512, 8)).unwrap();
    material.textures.normal = Some("textures/slab-normal.png".into());
    let added = save_material(root, Some(&receipt.after), material).unwrap();
    assert!(added.created);
    assert_ne!(
        added.material.uuid, before.uuid,
        "a new material gets a UUID"
    );
    let minted = crate::identity::files::read(root, Path::new("textures/slab-normal.png"))
        .unwrap()
        .expect("the texture got a sidecar");
    assert_eq!(added.material.textures.normal, Some(minted));
    assert_eq!(
        added.texture_files[&minted],
        Path::new("textures/slab-normal.png")
    );
    let library = MaterialLibrary::load(root).unwrap().unwrap();
    assert_eq!(library.materials.len(), 3);

    let empty = tempfile::tempdir().unwrap();
    let mut first = concrete_input();
    first.uuid = None;
    first.textures = TextureInput::default();
    assert!(
        save_material(empty.path(), None, first.clone())
            .unwrap()
            .created
    );
    assert!(matches!(
        save_material(empty.path(), None, first),
        Err(MaterialError::Stale)
    ));
}

#[test]
fn replacing_a_material_needs_its_uuid() {
    let folder = project();
    let root = folder.path();
    let mut material = concrete_input();
    material.uuid = None;
    let error = save_material(root, Some(LIBRARY), material.clone()).unwrap_err();
    assert!(
        matches!(&error, MaterialError::ReplacedWithoutUuid { id, uuid: found }
            if id == "concrete" && *found == uuid(CONCRETE)),
        "{error}"
    );
    assert!(error.to_string().contains(CONCRETE), "{error}");
    let unknown = uuid("01a2421a-2bcd-7f3c-b60b-49c1773f6c99");
    material.uuid = Some(unknown);
    assert!(matches!(
        save_material(root, Some(LIBRARY), material),
        Err(MaterialError::UnknownUuid(found)) if found == unknown
    ));
    assert_eq!(
        std::fs::read_to_string(root.join(MATERIALS_FILE)).unwrap(),
        LIBRARY,
        "a refused edit writes nothing"
    );
}

#[test]
fn a_replacement_named_by_uuid_keeps_it_under_a_new_id() {
    let folder = project();
    let root = folder.path();
    let mut material = concrete_input();
    material.id = "slab".into();
    let receipt = save_material(root, Some(LIBRARY), material).unwrap();
    assert!(!receipt.created);
    assert_eq!(receipt.material.uuid, uuid(CONCRETE));
    let library = MaterialLibrary::load(root).unwrap().unwrap();
    let ids: Vec<_> = library
        .materials
        .iter()
        .map(|found| found.id.as_str())
        .collect();
    assert_eq!(ids, ["slab", "paint"]);
}

#[test]
fn a_rejected_material_writes_no_sidecar() {
    let folder = project();
    let root = folder.path();
    std::fs::write(root.join("textures/new.png"), png_header(8, 8, 8)).unwrap();
    let mut material = concrete_input();
    material.id = "Not A Label".into();
    material.textures.normal = Some("textures/new.png".into());
    assert!(matches!(
        save_material(root, Some(LIBRARY), material),
        Err(MaterialError::InvalidId(_))
    ));
    assert!(!files_sidecar(&root.join("textures/new.png")).exists());
}

#[test]
fn assigning_a_material_keeps_other_lines_and_stores_its_uuid() {
    let folder = project();
    let root = folder.path();
    let path = Path::new("room.json");
    let assign = |expected: &str, ids: &[&str], material: Option<&str>| {
        apply_scene_edit(
            root,
            path,
            expected,
            SceneEdit::Material {
                ids: ids.iter().map(|id| (*id).to_owned()).collect(),
                material: material.map(str::to_owned),
            },
        )
    };
    let error = assign(&SCENE, &["wall"], Some("marble")).err().unwrap();
    assert!(
        matches!(&error, SceneEditError::Material(MaterialError::Undefined(id)) if id == "marble"),
        "{error}"
    );
    assert!(matches!(
        assign(&SCENE, &["door"], Some("concrete")),
        Err(SceneEditError::MissingObject(_))
    ));
    let receipt = assign(&SCENE, &["wall", "post"], Some("concrete")).unwrap();
    assert_eq!(receipt.after.lines().count(), SCENE.lines().count());
    let scene = Scene::from_json(&receipt.after).unwrap();
    assert_eq!(
        scene
            .object("post")
            .unwrap()
            .material
            .map(|uuid| uuid.to_string())
            .as_deref(),
        Some(CONCRETE)
    );
    let library = MaterialLibrary::load(root).unwrap();
    check_references(library.as_ref(), &scene).unwrap();
    assert!(matches!(
        check_references(None, &scene),
        Err(MaterialError::UnknownMaterial { .. })
    ));

    let cleared = assign(&receipt.after, &["post"], None).unwrap();
    let scene = Scene::from_json(&cleared.after).unwrap();
    assert_eq!(scene.object("post").unwrap().material, None);
    assert_eq!(
        scene
            .object("wall")
            .unwrap()
            .material
            .map(|uuid| uuid.to_string())
            .as_deref(),
        Some(CONCRETE)
    );
    // A tool may name the material by its UUID too.
    let by_uuid = assign(&cleared.after, &["post"], Some(PAINT)).unwrap();
    let scene = Scene::from_json(&by_uuid.after).unwrap();
    assert_eq!(
        scene
            .object("post")
            .unwrap()
            .material
            .map(|uuid| uuid.to_string())
            .as_deref(),
        Some(PAINT)
    );
}

#[test]
fn a_scene_material_is_a_uuid() {
    let text = SCENE.replacen(
        "\"color\":[9,9,9],",
        &format!("\"color\":[9,9,9],\"material\":\"{CONCRETE}\","),
        1,
    );
    Scene::from_json(&text).unwrap();
    let text = text.replacen(CONCRETE, "concrete", 1);
    assert!(matches!(Scene::from_json(&text), Err(SceneError::Json(_))));
}

#[test]
fn batched_scene_edits_set_and_check_materials() {
    use crate::scene_ops::{SceneOp, apply_scene_ops};
    let folder = project();
    let root = folder.path();
    let path = Path::new("room.json");
    let set = |material: serde_json::Value| -> SceneOp {
        serde_json::from_value(serde_json::json!({
            "op": "set_object", "id": "wall", "material": material
        }))
        .unwrap()
    };
    let error = apply_scene_ops(root, path, &SCENE, &[set("marble".into())]).unwrap_err();
    assert!(error.to_string().contains("marble"), "{error}");
    let receipt = apply_scene_ops(root, path, &SCENE, &[set("paint".into())]).unwrap();
    let scene = Scene::from_json(&receipt.after).unwrap();
    assert_eq!(
        scene
            .object("wall")
            .unwrap()
            .material
            .map(|uuid| uuid.to_string())
            .as_deref(),
        Some(PAINT)
    );
    let cleared =
        apply_scene_ops(root, path, &receipt.after, &[set(serde_json::Value::Null)]).unwrap();
    assert_eq!(
        Scene::from_json(&cleared.after)
            .unwrap()
            .object("wall")
            .unwrap()
            .material,
        None
    );
}

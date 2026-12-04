use std::path::Path;

use super::*;
use crate::scene_edit::{SceneEdit, SceneEditError, apply_scene_edit};

const LIBRARY: &str = r#"{"version":1,"materials":[
  {"id":"concrete","name":"Concrete","roughness":1,
   "textures":{"base_color":"textures/concrete.png","orm":"textures/concrete-orm.png"},
   "uv":{"projection":"world_box","tile_size":2}},
  {"id":"paint","name":"Painted steel","object_tint":true,"roughness":0.5,"metallic":1,
   "uv":{"projection":"object_box","tile_size":1}}
]}"#;

const SCENE_V3: &str = "{\"version\":3,\"objects\":[\n  {\"id\":\"wall\",\"center\":[0,1,0],\"size\":[4,2,0.2],\"color\":[9,9,9],\"solid\":true},\n  {\"id\":\"post\",\"center\":[3,1,0],\"size\":[0.2,2,0.2],\"color\":[8,8,8],\"solid\":true}\n]}\n";

/// The 26 header bytes `png_size` reads.
fn png_header(width: u32, height: u32, depth: u8) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([depth, 2, 0, 0, 0]);
    bytes
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    std::fs::create_dir(root.join("textures")).unwrap();
    for name in ["concrete.png", "concrete-orm.png"] {
        std::fs::write(root.join("textures").join(name), png_header(1024, 1024, 8)).unwrap();
    }
    std::fs::write(root.join(MATERIALS_FILE), LIBRARY).unwrap();
    std::fs::write(root.join("room.json"), SCENE_V3).unwrap();
    folder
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
    assert_eq!(
        library.material("concrete").unwrap().uv,
        UvMapping {
            projection: UvProjection::WorldBox,
            tile_size: 2.
        }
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
fn rejects_bad_ids_factors_tiles_and_paths() {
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
        replace("\"metallic\":1", "\"metallic\":1.5"),
        Err(MaterialError::InvalidFactors(_))
    ));
    assert!(matches!(
        replace("\"tile_size\":2", "\"tile_size\":0"),
        Err(MaterialError::InvalidTile(_))
    ));
    assert!(matches!(
        replace("textures/concrete.png", "../concrete.png"),
        Err(MaterialError::Texture { .. })
    ));
    assert!(matches!(
        replace("textures/concrete.png", "textures/concrete.jpg"),
        Err(MaterialError::Texture { .. })
    ));
    assert!(matches!(
        replace("\"version\":1", "\"kind\":\"steelgum.surface-materials\",\"version\":2"),
        Err(MaterialError::Version(error)) if error.problems[0].pointer == "/version"
    ));
    assert!(matches!(
        replace("\"world_box\"", "\"triplanar\""),
        Err(MaterialError::Parse { .. })
    ));
}

#[test]
fn reports_missing_and_unsupported_textures_at_load() {
    let folder = project();
    let root = folder.path();
    let texture = root.join("textures/concrete-orm.png");
    std::fs::remove_file(&texture).unwrap();
    let error = MaterialLibrary::load(root).unwrap_err().to_string();
    assert!(error.contains("concrete-orm.png"), "{error}");
    std::fs::write(&texture, png_header(1024, 1024, 16)).unwrap();
    let error = MaterialLibrary::load(root).unwrap_err().to_string();
    assert!(error.contains("16-bit"), "{error}");
    std::fs::write(&texture, png_header(MAX_TEXTURE_EDGE + 1, 4, 8)).unwrap();
    let error = MaterialLibrary::load(root).unwrap_err().to_string();
    assert!(error.contains("each edge"), "{error}");
    std::fs::write(&texture, b"GIF89a, not a PNG at all").unwrap();
    let error = MaterialLibrary::load(root).unwrap_err().to_string();
    assert!(error.contains("not a PNG"), "{error}");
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
    let mut material = concrete(root);
    material.roughness = 0.8;
    let receipt = save_material(root, Some(LIBRARY), material.clone()).unwrap();
    assert!(!receipt.created);
    assert_eq!(concrete(root).roughness, 0.8);
    assert!(matches!(
        save_material(root, Some(LIBRARY), material.clone()),
        Err(MaterialError::Stale)
    ));

    material.id = "slab".into();
    material.textures.normal = Some("textures/missing.png".into());
    let error = save_material(root, Some(&receipt.after), material.clone()).unwrap_err();
    assert!(matches!(error, MaterialError::Texture { .. }), "{error}");
    assert_eq!(
        std::fs::read_to_string(root.join(MATERIALS_FILE)).unwrap(),
        receipt.after
    );
    material.textures.normal = None;
    let added = save_material(root, Some(&receipt.after), material).unwrap();
    assert!(added.created);
    let library = MaterialLibrary::load(root).unwrap().unwrap();
    assert_eq!(library.materials.len(), 3);

    let empty = tempfile::tempdir().unwrap();
    let mut first = concrete(root);
    first.textures = MaterialTextures::default();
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
fn assigning_a_material_raises_an_older_scene_and_keeps_other_lines() {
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
    let error = assign(SCENE_V3, &["wall"], Some("marble")).err().unwrap();
    assert!(
        matches!(&error, SceneEditError::Material(MaterialError::Undefined(id)) if id == "marble"),
        "{error}"
    );
    assert!(matches!(
        assign(SCENE_V3, &["door"], Some("concrete")),
        Err(SceneEditError::MissingObject(_))
    ));
    let receipt = assign(SCENE_V3, &["wall", "post"], Some("concrete")).unwrap();
    assert!(
        receipt.after.starts_with("{\"version\":5,"),
        "{}",
        receipt.after
    );
    assert_eq!(receipt.after.lines().count(), SCENE_V3.lines().count());
    let scene = Scene::from_json(&receipt.after).unwrap();
    assert_eq!(
        scene.object("post").unwrap().material.as_deref(),
        Some("concrete")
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
        scene.object("wall").unwrap().material.as_deref(),
        Some("concrete")
    );
}

#[test]
fn older_scene_versions_cannot_name_materials() {
    let text = SCENE_V3.replacen(
        "\"solid\":true}",
        "\"solid\":true,\"material\":\"concrete\"}",
        1,
    );
    assert!(matches!(
        Scene::from_json(&text),
        Err(SceneError::MaterialNeedsVersion)
    ));
    let text = text.replacen("\"version\":3", "\"version\":5", 1);
    Scene::from_json(&text).unwrap();
    let text = text.replacen("\"concrete\"", "\"Concrete!\"", 1);
    assert!(matches!(
        Scene::from_json(&text),
        Err(SceneError::InvalidMaterialId(_))
    ));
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
    let error = apply_scene_ops(root, path, SCENE_V3, &[set("marble".into())]).unwrap_err();
    assert!(error.to_string().contains("marble"), "{error}");
    let receipt = apply_scene_ops(root, path, SCENE_V3, &[set("paint".into())]).unwrap();
    assert!(receipt.after.contains("\"version\": 5") || receipt.after.contains("\"version\":5"));
    let scene = Scene::from_json(&receipt.after).unwrap();
    assert_eq!(
        scene.object("wall").unwrap().material.as_deref(),
        Some("paint")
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

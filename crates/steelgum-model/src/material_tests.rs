//! Materials, images, UV sets and tangents of the textured fixture.

use std::f32::consts::FRAC_PI_2;
use std::path::{Path, PathBuf};

use glam::{Mat4, Vec3};
use steelgum::identity::project_files::ProjectFiles;
use steelgum::rendering::material::{AlphaMode, ImageRef, UvTransform, Wrap};
use steelgum_platform::error_chain::ErrorChain;

use crate::images::ImageReader;
use crate::skinning::{rest, skin};
use crate::{Model, textured_fixture};

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/textured.glb")
}

fn textured() -> Model {
    Model::load(&fixture_path()).expect("textured fixture")
}

#[test]
fn checked_in_textured_fixture_matches_the_generator() {
    let bytes = textured_fixture::glb();
    if std::env::var_os("STEELGUM_WRITE_FIXTURES").is_some() {
        std::fs::write(fixture_path(), &bytes).unwrap();
    }
    assert!(
        std::fs::read(fixture_path()).unwrap() == bytes,
        "textured.glb is stale; rerun with STEELGUM_WRITE_FIXTURES=1"
    );
    assert!(bytes.len() < 50 * 1024, "{} bytes", bytes.len());
}

#[test]
fn every_material_slot_sampler_and_transform_is_read() {
    let model = textured();
    let [painted, sign] = &model.materials[..] else {
        panic!("two materials");
    };
    let image = |slot: Option<crate::Texture>| slot.map(|texture| (texture.image, texture.uv_set));
    assert_eq!(image(painted.base_color_texture), Some((0, 0)));
    assert_eq!(image(painted.normal_texture), Some((1, 0)));
    assert_eq!(image(painted.metallic_roughness_texture), Some((2, 0)));
    assert_eq!(image(painted.occlusion_texture), Some((3, 1)));
    assert_eq!(painted.alpha, AlphaMode::Opaque);
    assert!(!painted.double_sided);

    assert_eq!(sign.alpha, AlphaMode::Mask { cutoff: 0.4 });
    assert!(sign.double_sided);
    assert_eq!(sign.emissive, [0.9, 0.45, 0.1]);
    assert_eq!(sign.roughness, 0.6);
    let colour = sign.base_color_texture.unwrap();
    assert_eq!(
        colour.transform,
        UvTransform {
            scale: [2., 2.],
            ..UvTransform::IDENTITY
        }
    );
    assert_eq!(
        colour.sampler.wrap,
        [Wrap::MirroredRepeat, Wrap::ClampToEdge]
    );
    assert!(colour.sampler.nearest);
    assert_eq!(sign.emissive_texture.unwrap().image, 4);

    let names: Vec<_> = model
        .images
        .iter()
        .map(|image| image.name.as_str())
        .collect();
    assert_eq!(names, textured_fixture::IMAGES);
    let paint = model.images[0].decode().unwrap();
    assert_eq!(
        (paint.width, paint.height, paint.rgba.len()),
        (64, 64, 64 * 64 * 4)
    );
    // The top-left texel is the red quadrant at full brightness.
    assert_eq!(&paint.rgba[..4], &[200, 60, 50, 255]);
}

#[test]
fn every_uv_set_is_read_and_a_normal_map_gets_tangents() {
    let model = textured();
    let crate_primitive = &model.meshes[0].primitives[0];
    assert_eq!(crate_primitive.uvs.len(), 2);
    assert_eq!(crate_primitive.uvs[0][0], [0., 1.]);
    assert_eq!(crate_primitive.uvs[1][0], [1., 0.]);
    let tangents = crate_primitive
        .tangents
        .as_ref()
        .expect("generated tangents");
    for ((tangent, normal), uv) in tangents
        .iter()
        .zip(&crate_primitive.normals)
        .zip(&crate_primitive.uvs[0])
    {
        let direction = Vec3::new(tangent[0], tangent[1], tangent[2]);
        assert!(
            (direction.length() - 1.).abs() < 1e-4,
            "{tangent:?} at {uv:?}"
        );
        assert!(direction.dot(*normal).abs() < 1e-4);
        assert!(tangent[3] == 1. || tangent[3] == -1.);
    }
    // On the front face (+Z) U runs along +X, so the tangent does too.
    assert!((Vec3::from_slice(&tangents[0][..3]) - Vec3::X).length() < 1e-4);
    // The sign has no normal map, so it gets no tangents.
    assert!(model.meshes[1].primitives[0].tangents.is_none());
}

#[test]
fn uvs_survive_cpu_skinning_and_tangents_turn_with_the_joint() {
    let model = textured();
    let skeleton = model.skeleton().unwrap();
    let world = vec![Mat4::from_rotation_y(FRAC_PI_2)];
    let parts = skin(&model, &skeleton, &world).unwrap();
    let still = rest(&model).unwrap();
    let primitive = &model.meshes[0].primitives[0];
    assert_eq!(parts[0].uvs, primitive.uvs);
    let tangent = parts[0].tangents.as_ref().unwrap()[0];
    // A quarter turn about Y takes +X to −Z and keeps the bitangent sign.
    assert!(
        (Vec3::from_slice(&tangent[..3]) - Vec3::NEG_Z).length() < 1e-4,
        "{tangent:?}"
    );
    assert_eq!(tangent[3], still[0].tangents.as_ref().unwrap()[0][3]);

    let mesh = parts[0].to_mesh_part();
    mesh.check_surface().unwrap();
    let material = mesh.material.as_ref().unwrap();
    // The material colour is in the vertex colours, so the material's is white.
    assert_eq!(material.base_color, [1.; 4]);
    assert_eq!(
        material.base_color_texture.as_ref().unwrap().image,
        ImageRef::Gltf {
            model: fixture_path(),
            image: 0
        }
    );
    assert_eq!(material.occlusion_texture.as_ref().unwrap().uv_set, 1);
    assert_eq!(mesh.uvs.len(), 2);
    let sign = parts[1].to_mesh_part();
    sign.check_surface().unwrap();
    assert!(sign.tangents.is_none());
}

#[test]
fn a_textured_model_parsed_from_bytes_cannot_name_its_images() {
    let model = Model::from_slice(&textured_fixture::glb(), Path::new(".")).unwrap();
    let error = rest(&model).unwrap_err().to_string();
    assert!(error.contains("material Painted is textured"), "{error}");
}

#[test]
fn external_images_load_and_missing_or_broken_ones_are_reported() {
    let folder = tempfile::tempdir().unwrap();
    textured_fixture::write_gltf(folder.path()).unwrap();
    let gltf = folder.path().join("textured.gltf");
    let reference = ImageRef::Gltf {
        model: gltf.clone(),
        image: 0,
    };
    let mut reader = ImageReader::new(folder.path(), ProjectFiles::default());
    let external = reader.pixels(&reference).unwrap();
    assert_eq!(external, textured().images[0].decode().unwrap());

    std::fs::write(folder.path().join("ridges.png"), b"not an image").unwrap();
    let model = Model::load(&gltf).unwrap();
    let broken = ErrorChain(&model.images[1].decode().unwrap_err()).to_string();
    assert!(
        broken.contains("image ridges") && broken.contains("neither PNG nor JPEG"),
        "{broken}"
    );

    std::fs::remove_file(folder.path().join("sign.png")).unwrap();
    let missing = ErrorChain(&Model::load(&gltf).unwrap_err()).to_string();
    assert!(missing.contains("sign.png (image sign)"), "{missing}");
    let file = ImageRef::File {
        path: "paint.png".into(),
    };
    assert_eq!(reader.pixels(&file).unwrap(), external);
}

#[test]
fn an_image_named_by_file_uuid_loads_through_its_sidecar() {
    let folder = tempfile::tempdir().unwrap();
    textured_fixture::write_gltf(folder.path()).unwrap();
    let identified =
        steelgum::identity::files::identify(folder.path(), Path::new("paint.png")).unwrap();
    let files = ProjectFiles::load(folder.path()).unwrap();
    let mut reader = ImageReader::new(folder.path(), files);
    let by_uuid = ImageRef::Asset {
        file: identified.uuid,
    };
    let by_path = ImageRef::File {
        path: "paint.png".into(),
    };
    assert_eq!(
        reader.pixels(&by_uuid).unwrap(),
        reader.pixels(&by_path).unwrap()
    );

    let unknown = ImageRef::Asset {
        file: steelgum::identity::Uuid::mint(),
    };
    let error = ErrorChain(&reader.pixels(&unknown).unwrap_err()).to_string();
    assert!(error.contains("no project file has the UUID"), "{error}");
}

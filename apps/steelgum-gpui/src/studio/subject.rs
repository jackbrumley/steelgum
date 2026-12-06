//! Resolve a render subject from the project: one model asset, scene
//! objects with the preview models the manifest binds to them, or a row of
//! material swatches.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use steelgum::identity::project_files::ProjectFiles;
use steelgum::materials::{MaterialLibrary, check_references};
use steelgum::project::{ProjectManifest, resolve_project_path};
use steelgum::rendering::model::{ModelFormat, StaticModel};
use steelgum::scene_links::read_scene;
use steelgum_bevy::scene::bound_model_transform;

use super::request::{Piece, RenderArgs};

/// Swatch cubes are this many metres on a side, spaced by half that again.
const SWATCH: f32 = 1.;

/// The pieces to draw, and the material library when any of them uses a material.
pub(crate) fn subject(
    root: &Path,
    args: &RenderArgs,
) -> Result<(Vec<Piece>, Option<MaterialLibrary>)> {
    if !args.materials.is_empty() {
        let library = MaterialLibrary::load(root)?
            .context("The project has no materials.json to take swatches from")?;
        return Ok((swatches(&library, &args.materials)?, Some(library)));
    }
    let pieces = pieces(root, args)?;
    let uses_materials = pieces.iter().any(|piece| {
        matches!(
            piece,
            Piece::Box {
                material: Some(_),
                ..
            }
        )
    });
    let library = if uses_materials {
        MaterialLibrary::load(root)?
    } else {
        None
    };
    Ok((pieces, library))
}

/// One cube per material in a row along −X, centred on the origin and resting on y = 0,
/// so the list reads left to right from the front (−Z).
fn swatches(library: &MaterialLibrary, ids: &[String]) -> Result<Vec<Piece>> {
    let spacing = SWATCH * 1.5;
    let start = -(ids.len() as f32 - 1.) * spacing * 0.5;
    ids.iter()
        .enumerate()
        .map(|(index, id)| {
            let material = library
                .lookup(id)
                .with_context(|| format!("materials.json has no material {id:?}"))?;
            Ok(Piece::Box {
                center: [-(start + index as f32 * spacing), SWATCH * 0.5, 0.],
                size: [SWATCH; 3],
                color: [255; 3],
                rotation: None,
                material: Some(material.uuid),
            })
        })
        .collect()
}

fn pieces(root: &Path, args: &RenderArgs) -> Result<Vec<Piece>> {
    if let Some(path) = &args.path {
        return Ok(vec![model(root, path, [0.; 3], None)?]);
    }
    let manifest =
        ProjectManifest::discover(root)?.context("The project's steelgum.json is missing")?;
    let scene_path = match &args.scene {
        Some(scene) => scene.clone(),
        None => manifest.starting_scene(root)?,
    };
    let file = read_scene(root, &scene_path)?;
    let scene = &file.scene;
    check_references(MaterialLibrary::load(root)?.as_ref(), scene)?;
    // Keep the request's order but render each object once.
    let mut objects = Vec::new();
    let mut seen = BTreeSet::new();
    for id in &args.objects {
        let Some(object) = scene.object(id) else {
            bail!("{} has no object {id:?}", scene_path.display());
        };
        if seen.insert(id.as_str()) {
            objects.push(object);
        }
    }
    for group in &args.groups {
        if scene.group(group).is_none() {
            bail!("{} has no group {group:?}", scene_path.display());
        }
        for object in scene.group_objects(group) {
            if seen.insert(object.id.as_str()) {
                objects.push(object);
            }
        }
    }
    if objects.is_empty() {
        bail!("The requested groups contain no objects");
    }
    let profile = manifest
        .rendering
        .as_ref()
        .and_then(|rendering| rendering.scene(scene.uuid()));
    let files = ProjectFiles::load(root)?;
    objects
        .into_iter()
        .map(|object| {
            let id = object.id.as_str();
            // A scene without a rendering profile binds no preview models.
            match profile.and_then(|profile| profile.model_binding(object.uuid)) {
                Some(binding) => {
                    // Placed as the viewport and the runner place it.
                    let origin = bound_model_transform(object, binding)
                        .translation
                        .to_array();
                    binding
                        .asset_path(&files)
                        .map_err(anyhow::Error::from)
                        .and_then(|asset| model(root, asset, origin, object.rotation))
                        .with_context(|| format!("Loading the preview model for {id}"))
                }
                None => Ok(Piece::Box {
                    center: object.center,
                    size: object.size,
                    color: object.color,
                    rotation: object.rotation,
                    material: object.material,
                }),
            }
        })
        .collect()
}

/// A model asset, checked to exist inside the project before the renderer starts.
fn model(root: &Path, asset: &Path, origin: [f32; 3], rotation: Option<[f32; 3]>) -> Result<Piece> {
    let path = resolve_project_path(root, asset)?;
    match ModelFormat::of(asset).map_err(anyhow::Error::msg)? {
        ModelFormat::Gltf => Ok(Piece::Gltf {
            path: asset.to_owned(),
            origin,
            rotation,
        }),
        ModelFormat::Preview => {
            // Read it now so a bad file is reported here rather than in the render log.
            StaticModel::read(&path).with_context(|| format!("Reading {}", path.display()))?;
            Ok(Piece::Preview {
                path,
                origin,
                rotation,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::request::validate;
    use bevy::math::Vec3;
    use serde_json::json;
    use std::path::PathBuf;

    const MODEL: &str = r#"{"kind":"steelgum.preview-model","version":2,"uuid":"01900000-0000-7000-8000-0000000000f1",
        "parts":[{"positions":[[0,0,0],[1,0,0],[0,1,0]],
        "normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],
        "indices":[0,1,2],"roughness":0.5}]}"#;

    fn project() -> Result<tempfile::TempDir> {
        let folder = tempfile::tempdir()?;
        let root = folder.path();
        std::fs::create_dir_all(root.join("scenes"))?;
        std::fs::create_dir_all(root.join("models"))?;
        std::fs::write(root.join("models/crate.preview.json"), MODEL)?;
        std::fs::write(root.join("models/rifle.glb"), b"glTF")?;
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
                "rendering":{"environment":{"background":[1,2,3],"ambient_brightness":1,
                  "sun_illuminance":1,"sun_from":[0,1,0],"sun_shadows":false},
                  "scenes":[{"scene":"2b07fb6b-87fe-5113-a764-17fb82174732","preview_models":[
                    {"asset":"01900000-0000-7000-8000-0000000000f1","objects":["1bca0aef-e128-5bf1-b97f-31b8b18649da"]}]}]}}"#,
        )?;
        std::fs::write(
            root.join("scenes/room.json"),
            steelgum::scene_fixture::upgrade(
                r#"{"version":2,"objects":[
  {"id":"crate","center":[0,0.5,0],"size":[1,1,2],"color":[1,2,3],"solid":true},
  {"id":"wall","center":[0,1,-5],"size":[10,2,1],"color":[9,9,9],"solid":true}
],"groups":[{"id":"store","name":"Store","members":["crate","wall"]}]}"#,
                "scenes/room.json",
            ),
        )?;
        Ok(folder)
    }

    fn resolve(root: &Path, value: serde_json::Value) -> Result<Vec<Piece>> {
        let mut value = value;
        value["views"] = json!([{"name": "front", "ortho": "front"}]);
        let args: RenderArgs = serde_json::from_value(value)?;
        validate(&args)?;
        pieces(root, &args)
    }

    #[test]
    fn resolves_bound_models_boxes_and_groups_once_each() -> Result<()> {
        let folder = project()?;
        let root = folder.path().canonicalize()?;
        let pieces = resolve(&root, json!({"objects": ["wall"], "groups": ["store"]}))?;
        assert_eq!(pieces.len(), 2);
        assert_eq!(
            pieces[0],
            Piece::Box {
                center: [0., 1., -5.],
                size: [10., 2., 1.],
                color: [9, 9, 9],
                rotation: None,
                material: None,
            }
        );
        // The default anchor puts the model's origin at the bottom centre.
        assert_eq!(
            pieces[1],
            Piece::Preview {
                path: root.join("models/crate.preview.json"),
                origin: [0., 0., 0.],
                rotation: None,
            }
        );
        Ok(())
    }

    #[test]
    fn a_bound_model_turns_with_its_object_as_in_the_viewport() -> Result<()> {
        let folder = project()?;
        let root = folder.path().canonicalize()?;
        std::fs::write(
            root.join("scenes/room.json"),
            steelgum::scene_fixture::upgrade(
                r#"{"version":4,"objects":[
  {"id":"crate","center":[0,0.5,0],"size":[1,1,2],"color":[1,2,3],"solid":true,
   "rotation":[0,0,90]}
]}"#,
                "scenes/room.json",
            ),
        )?;
        let pieces = resolve(&root, json!({"objects": ["crate"]}))?;
        let [
            Piece::Preview {
                origin, rotation, ..
            },
        ] = pieces.as_slice()
        else {
            panic!("the crate draws its preview model: {pieces:?}");
        };
        // Rolled 90 degrees, the bottom-centre anchor turns to the +X side.
        let origin = Vec3::from_array(*origin);
        assert!(
            origin.abs_diff_eq(Vec3::new(0.5, 0.5, 0.), 1e-6),
            "{origin}"
        );
        assert_eq!(*rotation, Some([0., 0., 90.]));
        Ok(())
    }

    #[test]
    fn resolves_material_swatches_and_rejects_unknown_ones() -> Result<()> {
        let folder = project()?;
        let root = folder.path().canonicalize()?;
        std::fs::write(
            root.join("materials.json"),
            r#"{"kind":"steelgum.surface-materials","version":2,"materials":[{"id":"paint",
                "uuid":"01a2421a-2bcd-7f3c-b60b-49c1773f6c91","name":"Paint","roughness":0.5,
                "uv":{"projection":"world_box","tile_size":1}}]}"#,
        )?;
        let request = |ids: serde_json::Value| -> Result<_> {
            let args: RenderArgs = serde_json::from_value(
                json!({"materials": ids, "views": [{"name": "front", "ortho": "front"}]}),
            )?;
            validate(&args)?;
            subject(&root, &args)
        };
        let (pieces, library) = request(json!(["paint", "paint"]))?;
        assert_eq!(pieces.len(), 2);
        assert!(library.is_some_and(|library| library.material("paint").is_some()));
        let Piece::Box {
            center, material, ..
        } = &pieces[0]
        else {
            panic!("swatches are boxes");
        };
        let paint = steelgum::Uuid::parse("01a2421a-2bcd-7f3c-b60b-49c1773f6c91")?;
        assert_eq!((center[0], *material), (0.75, Some(paint)));
        let unknown = request(json!(["marble"])).unwrap_err().to_string();
        assert!(unknown.contains("no material \"marble\""), "{unknown}");
        Ok(())
    }

    #[test]
    fn resolves_assets_and_reports_missing_ones() -> Result<()> {
        let folder = project()?;
        let root = folder.path().canonicalize()?;
        let glb = resolve(&root, json!({"path": "models/rifle.glb"}))?;
        assert_eq!(
            glb,
            [Piece::Gltf {
                path: PathBuf::from("models/rifle.glb"),
                origin: [0.; 3],
                rotation: None,
            }]
        );
        assert!(resolve(&root, json!({"path": "models/missing.glb"})).is_err());
        let outside = resolve(&root, json!({"path": "../outside.glb"})).unwrap_err();
        assert!(!outside.to_string().is_empty());
        let unknown = resolve(&root, json!({"objects": ["door"]})).unwrap_err();
        assert!(
            unknown.to_string().contains("no object \"door\""),
            "{unknown}"
        );
        let group = resolve(&root, json!({"groups": ["shop"]})).unwrap_err();
        assert!(group.to_string().contains("no group \"shop\""), "{group}");
        Ok(())
    }
}

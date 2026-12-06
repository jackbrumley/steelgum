//! The scene's bound models in the viewport, loaded through the same
//! [`SceneModels`] the game runner draws from.

use bevy::{ecs as bevy_ecs, prelude::*};
use std::path::Path;
use steelgum::SceneObject;
use steelgum::identity::project_files::ProjectFiles;

use steelgum::rendering::SceneRendering;
use steelgum_bevy::scene::{BoundModel, BoundModelError, PreviewMaterials, SceneMesh, SceneModels};

use super::View;
use steelgum_platform::error_chain::ErrorChain;

/// Where a bound model's origin sits in its object, so a transform preview
/// moves it with the box.
#[derive(Component, Clone)]
pub(super) struct Anchor(BoundModel);

impl Anchor {
    pub(super) fn translation(&self, center: [f32; 3], size: [f32; 3], rotation: Quat) -> Vec3 {
        Vec3::from_array(center) + rotation * self.0.offset(size)
    }
}

/// Load the bound models of the view's scene, with a notice for each asset
/// that could not be loaded.
pub(super) fn load(world: &mut World, view: &View, unlit: bool) -> (SceneModels, Vec<String>) {
    let Some((root, profile)) = view.project_root.as_deref().zip(view.scene_rendering()) else {
        return (SceneModels::default(), Vec::new());
    };
    // Each load starts afresh, so a reloaded scene frees the last one's textures.
    let files = match ProjectFiles::load(root) {
        Ok(files) => files,
        Err(error) => {
            let notice = format!("Bound models are drawn as boxes: {}", ErrorChain(&error));
            steelgum_platform::log::warn(format_args!("Viewport: {notice}"));
            return (SceneModels::default(), vec![notice]);
        }
    };
    world.insert_resource(PreviewMaterials::new(root, files));
    load_profile(world, root, profile, unlit)
}

fn load_profile(
    world: &mut World,
    root: &Path,
    profile: &SceneRendering,
    unlit: bool,
) -> (SceneModels, Vec<String>) {
    let (models, errors) = SceneModels::load(world, root, profile, unlit);
    // The editor keeps showing the scene, so the author can fix the file:
    // the objects of a model that fails draw as boxes. That fallback is
    // logged and shown over the view, naming the objects, the file and the
    // reason.
    let notices = errors
        .iter()
        .map(|error| {
            let notice = fallback_notice(profile, error);
            steelgum_platform::log::warn(format_args!("Viewport: {notice}"));
            notice
        })
        .collect();
    (models, notices)
}

/// "Drawn as boxes: crate, barrel. could not load model …: reason".
fn fallback_notice(profile: &SceneRendering, error: &BoundModelError) -> String {
    let objects: Vec<&str> = profile
        .preview_models
        .iter()
        .filter(|binding| binding.asset == error.asset())
        .flat_map(|binding| binding.objects.iter().map(String::as_str))
        .collect();
    format!(
        "Drawn as boxes: {}. {}",
        objects.join(", "),
        ErrorChain(error)
    )
}

/// Spawn `object`'s bound model in place of its box. Returns false when it
/// has none.
pub(super) fn spawn(models: &SceneModels, world: &mut World, object: &SceneObject) -> bool {
    let Some(model) = models.get(object.id.as_str()) else {
        return false;
    };
    let parent = world
        .spawn((
            SceneMesh {
                id: object.id.clone(),
                rest_y: object.center[1],
            },
            Anchor(model.clone()),
            model.transform(object),
            Visibility::default(),
        ))
        .id();
    for (mesh, material) in model.parts() {
        world.spawn((
            mesh.clone(),
            material.clone(),
            Transform::IDENTITY,
            ChildOf(parent),
        ));
    }
    true
}

#[cfg(test)]
mod tests {
    use bevy::asset::AssetPlugin;
    use steelgum::project::ProjectManifest;

    use super::*;

    const TRIANGLE: &str = r#"{"parts":[{"positions":[[0,0,0],[1,0,0],[0,1,0]],
        "normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],
        "indices":[0,1,2],"roughness":0.5}]}"#;

    #[test]
    fn a_model_that_fails_is_drawn_as_its_boxes_with_a_notice() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        std::fs::create_dir_all(root.join("models")).unwrap();
        std::fs::write(root.join("models/crate.preview.json"), TRIANGLE).unwrap();
        std::fs::write(
            root.join("steelgum.json"),
            r#"{"version":1,"name":"Test","scene":"room.json","runner":null,"assets":null,
  "rendering":{"environment":{"background":[0,0,0],"ambient_brightness":1,
    "sun_illuminance":1,"sun_from":[0,1,0],"sun_shadows":false},
    "scenes":[{"scene":"room.json","preview_models":[
      {"asset":"models/crate.preview.json","objects":["crate"]},
      {"asset":"models/gone.preview.json","objects":["barrel","drum"]}]}]}}"#,
        )
        .unwrap();
        let rendering = ProjectManifest::discover(root)
            .unwrap()
            .unwrap()
            .rendering
            .unwrap();
        let profile = rendering.scene(Path::new("room.json")).unwrap();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>();
        let world = app.world_mut();
        world.insert_resource(PreviewMaterials::new(root, ProjectFiles::default()));

        let (models, notices) = load_profile(world, root, profile, false);
        assert!(models.get("crate").is_some());
        assert!(models.get("barrel").is_none());
        let [notice] = notices.as_slice() else {
            panic!("one notice for the one failed asset: {notices:?}");
        };
        assert!(
            notice.starts_with("Drawn as boxes: barrel, drum.")
                && notice.contains("models/gone.preview.json"),
            "{notice}"
        );
    }
}

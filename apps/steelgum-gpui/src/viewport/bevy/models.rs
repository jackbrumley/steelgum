//! The scene's bound models in the viewport, loaded through the same
//! [`SceneModels`] the game runner draws from.

use bevy::{ecs as bevy_ecs, prelude::*};
use std::path::Path;
use steelgum::identity::project_files::ProjectFiles;
use steelgum::{Scene, SceneObject};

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
    world.insert_resource(PreviewMaterials::new(
        root,
        ProjectFiles::clone(&view.files),
    ));
    let bound = Bound {
        root,
        profile,
        files: &view.files,
        scene: view.review.after(),
    };
    load_profile(world, &bound, unlit)
}

/// A scene's model bindings with what resolves them: the project's file
/// UUIDs for the assets, and the scene for the objects' labels.
struct Bound<'a> {
    root: &'a Path,
    profile: &'a SceneRendering,
    files: &'a ProjectFiles,
    scene: &'a Scene,
}

fn load_profile(world: &mut World, bound: &Bound<'_>, unlit: bool) -> (SceneModels, Vec<String>) {
    let (models, errors) = SceneModels::load(world, bound.root, bound.profile, bound.files, unlit);
    // The editor keeps showing the scene, so the author can fix the file:
    // the objects of a model that fails draw as boxes. That fallback is
    // logged and shown over the view, naming the objects, the file and the
    // reason.
    let notices = errors
        .iter()
        .map(|error| {
            let notice = fallback_notice(bound, error);
            steelgum_platform::log::warn(format_args!("Viewport: {notice}"));
            notice
        })
        .collect();
    (models, notices)
}

/// "Drawn as boxes: crate, barrel. could not find model …: reason".
fn fallback_notice(bound: &Bound<'_>, error: &BoundModelError) -> String {
    let objects: Vec<String> = (bound.profile.preview_models.iter())
        .filter(|binding| binding.asset == error.asset())
        .flat_map(|binding| binding.objects.iter())
        .map(|uuid| {
            bound
                .scene
                .label_of(*uuid)
                .map_or_else(|| uuid.to_string(), str::to_owned)
        })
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
    let Some(model) = models.get(object.uuid) else {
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
    use steelgum::scene_fixture::ROOM;

    use super::*;

    const ROOM_PATH: &str = "scenes/room.json";

    /// The UUID the preview model file at `path` stores.
    fn model(path: &str) -> steelgum::Uuid {
        steelgum::identity::files::derive(steelgum::scene_fixture::project(), Path::new(path))
    }

    #[test]
    fn a_model_that_fails_is_drawn_as_its_boxes_with_a_notice() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let room = steelgum::scene_fixture::upgrade(
            r#"{"version":5,"objects":[
  {"id":"crate","center":[0,0.5,0],"size":[1,1,1],"color":[9,9,9],"solid":true},
  {"id":"barrel","center":[2,0.5,0],"size":[1,1,1],"color":[9,9,9],"solid":true},
  {"id":"drum","center":[4,0.5,0],"size":[1,1,1],"color":[9,9,9],"solid":true}]}"#,
            ROOM_PATH,
        );
        let object = |label| steelgum::scene_fixture::object(ROOM_PATH, label);
        let crate_model = "models/crate.preview.json";
        let gone = model("models/gone.preview.json");
        std::fs::create_dir_all(root.join("models")).unwrap();
        std::fs::create_dir_all(root.join("scenes")).unwrap();
        std::fs::write(root.join(ROOM_PATH), &room).unwrap();
        std::fs::write(
            root.join(crate_model),
            format!(
                r#"{{"kind":"steelgum.preview-model","version":2,"uuid":"{}",
  "parts":[{{"positions":[[0,0,0],[1,0,0],[0,1,0]],
    "normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],
    "indices":[0,1,2],"roughness":0.5}}]}}"#,
                model(crate_model)
            ),
        )
        .unwrap();
        std::fs::write(
            root.join("steelgum.json"),
            format!(
                r#"{{"kind":"steelgum.project","version":2,"uuid":"{project}","name":"Test",
  "scene":"{ROOM}",
  "rendering":{{"environment":{{"background":[0,0,0],"ambient_brightness":1,
    "sun_illuminance":1,"sun_from":[0,1,0],"sun_shadows":false}},
    "scenes":[{{"scene":"{ROOM}","preview_models":[
      {{"asset":"{crate_asset}","objects":["{crate_box}"]}},
      {{"asset":"{gone}","objects":["{barrel}","{drum}"]}}]}}]}}}}"#,
                project = steelgum::scene_fixture::project(),
                crate_asset = model(crate_model),
                crate_box = object("crate"),
                barrel = object("barrel"),
                drum = object("drum"),
            ),
        )
        .unwrap();
        let manifest = ProjectManifest::discover(root).unwrap().unwrap();
        let rendering = manifest.rendering.unwrap();
        let profile = rendering.scene(manifest.scene).unwrap();
        let files = ProjectFiles::load(root).unwrap();
        let scene = Scene::from_json(&room).unwrap();
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Mesh>()
            .init_asset::<StandardMaterial>()
            .init_asset::<Image>();
        let world = app.world_mut();
        world.insert_resource(PreviewMaterials::new(root, files.clone()));

        let bound = Bound {
            root,
            profile,
            files: &files,
            scene: &scene,
        };
        let (models, notices) = load_profile(world, &bound, false);
        assert!(models.get(object("crate")).is_some());
        assert!(models.get(object("barrel")).is_none());
        let [notice] = notices.as_slice() else {
            panic!("one notice for the one failed asset: {notices:?}");
        };
        assert!(
            notice.starts_with("Drawn as boxes: barrel, drum.")
                && notice.contains(&gone.to_string()),
            "{notice}"
        );
    }
}

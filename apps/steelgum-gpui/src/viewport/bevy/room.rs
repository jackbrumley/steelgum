//! The scene's boxes and preview models, drawn with the project's surface materials.

use bevy::prelude::*;
use steelgum_bevy::scene::{
    SceneAssets, SceneLight, SceneMesh, SurfaceMaterials, scene_light, scene_mesh,
};

use super::{Cube, View, models};
use crate::viewport::frame::FrameInput;
use steelgum_platform::error_chain::ErrorChain;

/// Draw the scene again, and return a notice for each bound model drawn as
/// a box instead.
pub(super) fn rebuild(world: &mut World, view: &View, frame: &FrameInput<'_>) -> Vec<String> {
    let previous = world
        .query_filtered::<Entity, Or<(With<SceneMesh>, With<SceneLight>)>>()
        .iter(world)
        .collect::<Vec<_>>();
    for entity in previous {
        world.despawn(entity);
    }
    let cube = world.resource::<Cube>().0.clone();
    let (models, notices) = models::load(world, view, frame.flat_lighting());
    sync(world, view);
    for object in frame.visible_objects() {
        // The same light the game casts from this object.
        if let Some(light) = scene_light(object) {
            light.spawn_in(world);
        }
        if models::spawn(&models, world, object) {
            continue;
        }
        let bundle = world.resource_scope(|world, surfaces: Mut<SurfaceMaterials>| {
            world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
                scene_mesh(
                    object,
                    &mut SceneAssets {
                        cube: cube.clone(),
                        meshes: &mut meshes,
                        materials: &mut world.resource_mut::<Assets<StandardMaterial>>(),
                        surfaces: &surfaces,
                    },
                    frame.flat_lighting(),
                )
            })
        });
        world.spawn(bundle);
    }
    notices
}

/// Load the view's material library once, reusing its textures until the library changes.
fn sync(world: &mut World, view: &View) {
    let current = world
        .get_resource::<SurfaceMaterials>()
        .and_then(SurfaceMaterials::library);
    let unchanged = match (current, &view.materials) {
        (Some(loaded), Some(wanted)) => std::sync::Arc::ptr_eq(loaded, wanted),
        (None, None) => world.contains_resource::<SurfaceMaterials>(),
        _ => false,
    };
    if unchanged {
        return;
    }
    let surfaces = match view.materials.clone().zip(view.project_root.as_deref()) {
        Some((library, root)) => {
            SurfaceMaterials::load(root, library, &mut world.resource_mut::<Assets<Image>>())
                .unwrap_or_else(|error| {
                    // Objects with materials draw magenta until the texture is fixed.
                    steelgum_platform::log::warn(format_args!(
                        "Could not load surface materials: {}",
                        ErrorChain(&error)
                    ));
                    SurfaceMaterials::default()
                })
        }
        None => SurfaceMaterials::default(),
    };
    world.insert_resource(surfaces);
}

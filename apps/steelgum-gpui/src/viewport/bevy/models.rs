//! The scene's bound models in the viewport, loaded through the same
//! [`SceneModels`] the game runner draws from.

use bevy::{ecs as bevy_ecs, prelude::*};
use steelgum::SceneObject;
use steelgum_bevy::scene::{BoundModel, PreviewMaterials, SceneMesh, SceneModels};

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

pub(super) fn load(world: &mut World, view: &View, unlit: bool) -> SceneModels {
    let Some((root, profile)) = view.project_root.as_deref().zip(view.scene_rendering()) else {
        return SceneModels::default();
    };
    // Each load starts afresh, so a reloaded scene frees the last one's textures.
    world.insert_resource(PreviewMaterials::new(root));
    let (models, errors) = SceneModels::load(world, root, profile, unlit);
    // The editor keeps showing the scene: an object whose model fails draws
    // as its box, and the log names the file and the reason.
    for error in errors {
        steelgum_platform::log::warn(format_args!(
            "Drawing the box instead: {}",
            ErrorChain(&error)
        ));
    }
    models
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

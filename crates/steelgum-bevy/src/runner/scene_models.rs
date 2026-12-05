//! The runner draws each scene object's bound model, so a game needs no
//! code to show its props.
//!
//! A scene's `rendering.scenes` entry binds model assets to object IDs
//! (`preview_models`). Before the game's plugin builds, the runner checks
//! every binding (the scene has the objects, the files resolve) and loads
//! every bound asset through [`SceneModels`], the loader the editor
//! viewport uses too. A rules-only playtest checks the objects only: like
//! its textures and sound clips, it needs no model file. A missing object or a model that cannot be read stops
//! the run with the file and the reason, as a bad material does.
//!
//! When a scene box ([`SceneMesh`]) of the displayed scene is spawned or
//! drawn again, a bound object stops drawing its box and gets the model
//! as a child, at the binding's anchor and turned with the object. The box
//! entity stays: its transform still carries the object's place and size,
//! movers still move it, and colliders and playtests read the scene data,
//! not the drawing. Models are drawn lit.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use bevy::prelude::*;
use steelgum::rendering::ProjectRendering;
use steelgum::scene_links::read_scene;
use steelgum_platform::error_chain::ErrorChain;

use super::session::Project;
use crate::scene::{DisplayedScene, PreviewMaterials, SceneMesh, SceneModels};

/// Every rendered scene's bound models, by project-relative scene path.
#[derive(Resource, Default)]
pub struct BoundModels {
    scenes: HashMap<PathBuf, SceneModels>,
}

impl BoundModels {
    /// The models bound in `scene`, if it binds any.
    pub fn scene(&self, scene: &std::path::Path) -> Option<&SceneModels> {
        self.scenes.get(scene)
    }
}

/// The child of a scene box that holds its bound model's parts.
#[derive(Component)]
pub struct BoundModelRoot;

/// Check the project's model bindings and, when `decode` is set, load
/// them. A rules-only run draws nothing, so it checks that each bound
/// object is in its scene but reads no model file.
pub(crate) fn plugin(app: &mut App, project: Option<&Project>, decode: bool) -> Result<(), String> {
    let rendering = project.and_then(|project| {
        project
            .manifest
            .rendering
            .as_ref()
            .map(|rendering| (project.root.as_path(), rendering))
    });
    let models = match rendering {
        Some((root, rendering)) => load(app.world_mut(), root, rendering, decode)?,
        None => BoundModels::default(),
    };
    app.insert_resource(models).add_systems(
        PostUpdate,
        dress_bound_objects.before(TransformSystems::Propagate),
    );
    Ok(())
}

/// Check and load every scene's bindings. Needs the asset plugins when
/// `decode` is set.
pub(crate) fn load(
    world: &mut World,
    root: &std::path::Path,
    rendering: &ProjectRendering,
    decode: bool,
) -> Result<BoundModels, String> {
    let started = Instant::now();
    let mut models = BoundModels::default();
    let profiles = rendering
        .scenes
        .iter()
        .filter(|profile| !profile.preview_models.is_empty());
    for profile in profiles {
        let in_scene = |problem: String| {
            format!(
                "Model bindings of {} in steelgum.json: {problem}",
                profile.scene.display()
            )
        };
        let scene = read_scene(root, &profile.scene)
            .map_err(|error| in_scene(ErrorChain(&error).to_string()))?
            .scene;
        profile.check_model_objects(&scene).map_err(in_scene)?;
        // A rules-only run draws nothing and, like its textures and sound
        // clips, needs no model file.
        if !decode {
            continue;
        }
        if !world.contains_resource::<Assets<StandardMaterial>>() {
            return Err("The runner loads bound models after the asset plugins".into());
        }
        if !world.contains_resource::<PreviewMaterials>() {
            world.insert_resource(PreviewMaterials::new(root));
        }
        let (scene_models, errors) = SceneModels::load(world, root, profile, false);
        if let Some(error) = errors.first() {
            return Err(in_scene(ErrorChain(error).to_string()));
        }
        models.scenes.insert(profile.scene.clone(), scene_models);
    }
    let objects: usize = models.scenes.values().map(SceneModels::len).sum();
    if objects > 0 {
        steelgum_platform::log::info(format_args!(
            "Steelgum runner: loaded bound models for {objects} objects in {} scenes in {:.1} ms",
            models.scenes.len(),
            started.elapsed().as_secs_f64() * 1000.
        ));
    }
    Ok(models)
}

/// Draw a bound object's model in place of its box, each time its box is
/// spawned or drawn again.
fn dress_bound_objects(
    mut commands: Commands,
    models: Res<BoundModels>,
    displayed: Option<Res<DisplayedScene>>,
    boxes: Query<(Entity, &SceneMesh, Option<&Children>), Changed<SceneMesh>>,
    dressed: Query<(), With<BoundModelRoot>>,
) {
    let Some(displayed) = displayed else {
        return;
    };
    let Some(scene_models) = models.scene(displayed.path()) else {
        return;
    };
    for (entity, mesh, children) in &boxes {
        // A redrawn box loses its last model first, so an edit never leaves two.
        for child in children.into_iter().flatten() {
            if dressed.contains(*child) {
                commands.entity(*child).despawn();
            }
        }
        let (Some(model), Some(object)) = (
            scene_models.get(&mesh.id),
            displayed.scene().object(&mesh.id),
        ) else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(Mesh3d, MeshMaterial3d<StandardMaterial>)>()
            .with_children(|parent| {
                parent
                    .spawn((
                        BoundModelRoot,
                        model.in_box(object.size),
                        Visibility::Inherited,
                    ))
                    .with_children(|root| {
                        for (mesh, material) in model.parts() {
                            root.spawn((mesh.clone(), material.clone(), Transform::IDENTITY));
                        }
                    });
            });
    }
}

#[cfg(test)]
#[path = "scene_models_tests.rs"]
mod tests;

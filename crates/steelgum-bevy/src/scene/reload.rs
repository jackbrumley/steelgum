//! Applies reloaded scenes and surface materials to the drawn scene meshes.
//!
//! The scene renderer owns the meshes it draws from authored objects, so it
//! owns their reload too. A game that draws its scene with [`scene_mesh`]
//! inserts [`DisplayedScene`] and adds [`SceneReloadPlugin`]. When the scene
//! file changes, changed objects get new transforms, meshes and materials,
//! deleted objects disappear and new objects appear. When `materials.json`
//! changes, the library is decoded again and every object with a material
//! is redrawn with it. Game rules that read the scene, such as colliders,
//! register their own [`LiveReloadApp::on_scene_reload`] hook.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use steelgum::materials::MaterialLibrary;
use steelgum::{Scene, SceneObject};

use super::{SceneAssets, SceneMesh, SurfaceMaterials, scene_mesh};
use crate::live_reload::{LiveReload, LiveReloadApp, ReloadRejected, Reloaded, SceneReloaded};
use steelgum_platform::error_chain::ErrorChain;

type DrawFilter = Box<dyn Fn(&SceneObject) -> bool + Send + Sync>;

/// The authored scene a game draws with [`scene_mesh`], which reloads compare against.
#[derive(Resource)]
pub struct DisplayedScene {
    path: PathBuf,
    scene: Arc<Scene>,
    unlit: bool,
    draws: Option<DrawFilter>,
}

impl DisplayedScene {
    /// `path` is project-relative, as the watcher follows it.
    pub fn new(path: impl Into<PathBuf>, scene: Arc<Scene>) -> Self {
        Self {
            path: path.into(),
            scene,
            unlit: false,
            draws: None,
        }
    }

    /// Draw with flat colours, as [`scene_mesh`]'s `unlit` does.
    pub fn unlit(mut self, unlit: bool) -> Self {
        self.unlit = unlit;
        self
    }

    /// Which new objects to draw. Pass the same rule the game used when it
    /// spawned the scene, such as skipping editor-only markers. The default
    /// draws every object.
    pub fn draws(mut self, filter: impl Fn(&SceneObject) -> bool + Send + Sync + 'static) -> Self {
        self.draws = Some(Box::new(filter));
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn scene(&self) -> &Arc<Scene> {
        &self.scene
    }

    /// Whether the game's draw rule draws this object.
    pub fn draws_object(&self, object: &SceneObject) -> bool {
        self.draws.as_ref().is_none_or(|draws| draws(object))
    }
}

/// Keeps the drawn scene meshes in step with the scene and material files.
/// Needs [`crate::live_reload::LiveReloadPlugin`].
pub struct SceneReloadPlugin;

impl Plugin for SceneReloadPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            follow_displayed_scene.before(crate::live_reload::LiveReloadSystems::Poll),
        )
        .on_reload::<MaterialLibrary, _>(apply_materials.before(apply_scene))
        .on_scene_reload(apply_scene);
    }
}

/// Watch the scene the game displays, and stop watching the one it left.
fn follow_displayed_scene(
    displayed: Option<Res<DisplayedScene>>,
    live: Option<ResMut<LiveReload>>,
    mut followed: Local<Option<PathBuf>>,
) {
    let (Some(displayed), Some(mut live)) = (displayed, live) else {
        return;
    };
    if followed.as_deref() == Some(displayed.path()) {
        return;
    }
    if let Some(previous) = followed.take() {
        live.unwatch_scene(&previous);
    }
    live.watch_scene(displayed.path());
    *followed = Some(displayed.path().to_owned());
}

/// The scene meshes a game drew and the assets that draw new ones.
#[derive(SystemParam)]
struct Drawing<'w, 's> {
    commands: Commands<'w, 's>,
    drawn: Query<'w, 's, (Entity, &'static SceneMesh)>,
    meshes: ResMut<'w, Assets<Mesh>>,
    materials: ResMut<'w, Assets<StandardMaterial>>,
    /// The unit cube untextured objects share.
    cube: Local<'s, Option<Handle<Mesh>>>,
}

impl Drawing<'_, '_> {
    /// Draw each object again, or for the first time when `spawn` allows it.
    fn redraw<'a>(
        &mut self,
        objects: impl IntoIterator<Item = &'a SceneObject>,
        surfaces: &SurfaceMaterials,
        unlit: bool,
        spawn: impl Fn(&SceneObject) -> bool,
    ) {
        let mut drawn: HashMap<&str, Vec<Entity>> = HashMap::new();
        for (entity, mesh) in &self.drawn {
            drawn.entry(mesh.id.as_str()).or_default().push(entity);
        }
        let meshes = &mut self.meshes;
        let cube = self
            .cube
            .get_or_insert_with(|| meshes.add(Cuboid::new(1., 1., 1.)))
            .clone();
        let mut assets = SceneAssets {
            cube,
            meshes,
            materials: &mut self.materials,
            surfaces,
        };
        for object in objects {
            match drawn.get(object.id.as_str()) {
                Some(entities) => {
                    for entity in entities {
                        self.commands.entity(*entity).insert(scene_mesh(
                            object,
                            &mut assets,
                            unlit,
                        ));
                    }
                }
                None if spawn(object) => {
                    self.commands.spawn(scene_mesh(object, &mut assets, unlit));
                }
                None => {}
            }
        }
    }

    fn remove(&mut self, id: &str) {
        for (entity, mesh) in &self.drawn {
            if mesh.id == id {
                self.commands.entity(entity).despawn();
            }
        }
    }
}

fn apply_scene(
    mut reloads: MessageReader<SceneReloaded>,
    displayed: Option<ResMut<DisplayedScene>>,
    surfaces: Res<SurfaceMaterials>,
    mut drawing: Drawing,
) {
    let Some(mut displayed) = displayed else {
        return;
    };
    let Some(reload) = reloads
        .read()
        .filter(|reload| reload.path == displayed.path)
        .last()
    else {
        return;
    };
    let old = Arc::clone(&displayed.scene);
    let changed = reload
        .scene
        .objects()
        .iter()
        .filter(|object| old.object(&object.id) != Some(*object));
    drawing.redraw(changed, &surfaces, displayed.unlit, |object| {
        displayed.draws_object(object)
    });
    for object in old.objects() {
        if reload.scene.object(&object.id).is_none() {
            drawing.remove(&object.id);
        }
    }
    displayed.scene = Arc::clone(&reload.scene);
}

fn apply_materials(
    mut reloads: MessageReader<Reloaded<MaterialLibrary>>,
    live: Option<Res<LiveReload>>,
    displayed: Option<Res<DisplayedScene>>,
    mut surfaces: ResMut<SurfaceMaterials>,
    mut images: ResMut<Assets<Image>>,
    mut rejected: MessageWriter<ReloadRejected>,
    mut drawing: Drawing,
) {
    let (Some(reload), Some(live)) = (reloads.read().last(), live) else {
        return;
    };
    match SurfaceMaterials::load(live.root(), Arc::clone(&reload.document), &mut images) {
        Ok(loaded) => *surfaces = loaded,
        Err(error) => {
            steelgum_platform::log::warn(format_args!(
                "Steelgum live reload kept the last valid materials: {}",
                ErrorChain(&error)
            ));
            rejected.write(ReloadRejected {
                path: reload.path.clone(),
                reason: ErrorChain(&error).to_string(),
            });
            return;
        }
    }
    if let Some(displayed) = displayed {
        let textured = displayed
            .scene
            .objects()
            .iter()
            .filter(|object| object.material.is_some());
        drawing.redraw(textured, &surfaces, displayed.unlit, |_| false);
    }
}

#[cfg(test)]
mod tests;

//! The running scene's colliders, which characters move through.

use std::sync::Arc;

use bevy::prelude::*;
use steelgum::Scene;
use steelgum_physics::SceneColliders;
use steelgum_platform::error_chain::ErrorChain;

use crate::runner::SceneLogic;

/// The colliders of the scene the scene logic runs, each blocking the
/// collision layers its object blocks, with its
/// destructible structures as simulated pieces, where the logic has moved
/// them. The runner rebuilds it when the scene changes and moves door and
/// lift colliders with the logic before each character move. The runner
/// does not step the structures' simulation: a game that breaks them
/// steps it through [`SceneCollision::colliders_mut`].
#[derive(Resource)]
pub struct SceneCollision {
    scene: Arc<Scene>,
    colliders: SceneColliders,
}

impl SceneCollision {
    fn new(scene: Arc<Scene>) -> Self {
        let colliders = SceneColliders::with_structures(&scene);
        Self { scene, colliders }
    }

    pub fn colliders(&self) -> &SceneColliders {
        &self.colliders
    }

    pub fn colliders_mut(&mut self) -> &mut SceneColliders {
        &mut self.colliders
    }
}

/// Keep the colliders on the logic's scene, with its movers where they are now.
pub(super) fn follow_logic(
    mut commands: Commands,
    logic: Option<Res<SceneLogic>>,
    collision: Option<ResMut<SceneCollision>>,
    mut reported: Local<bool>,
) {
    let Some(logic) = logic else {
        return;
    };
    let scene = logic.shared_scene();
    let mut fresh = None;
    let colliders = match collision {
        Some(collision) if Arc::ptr_eq(&collision.scene, scene) => {
            &mut collision.into_inner().colliders
        }
        _ => {
            &mut fresh
                .insert(SceneCollision::new(Arc::clone(scene)))
                .colliders
        }
    };
    let followed = colliders.follow(logic.logic());
    if let Some(fresh) = fresh {
        commands.insert_resource(fresh);
    }
    match followed {
        Ok(()) => *reported = false,
        Err(error) => {
            if !*reported {
                steelgum_platform::log::error(format_args!(
                    "Steelgum runner: character colliders could not follow the scene logic: {}",
                    ErrorChain(&error)
                ));
                *reported = true;
            }
        }
    }
}

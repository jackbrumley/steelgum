//! Scene objects a game moves itself, such as a vehicle the player drives.
//!
//! The game marks the entity that carries such an object with
//! [`GamePlaced`] and moves its `Transform` in its own rules. Each fixed
//! tick, after the game's `FixedUpdate` and before the runner steps scene
//! logic, the runner hands each marked transform to
//! [`steelgum::logic::Logic::place`], so the object's interactable, its
//! triggers, its colliders (through `SceneColliders::follow`) and its
//! scene mesh go where the game put it.

use std::collections::BTreeSet;

use bevy::prelude::*;
use steelgum::logic::Pose;
use steelgum_platform::error_chain::ErrorChain;

use super::logic::SceneLogic;
use crate::scene::rotation_degrees;

/// Marks an entity whose `Transform` places a scene object the game moves
/// itself. The entity is top-level, so its `Transform` is its place in the
/// world. An object with a mover moves only by scene logic, and a
/// destructible structure piece only by physics; marking either is an
/// error the runner logs once.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct GamePlaced {
    /// The scene object's stable ID.
    pub object: String,
}

/// Place every marked object where its entity is now.
pub(super) fn place_game_objects(
    mut scene_logic: ResMut<SceneLogic>,
    placed: Query<(&GamePlaced, &Transform)>,
    mut refused: Local<BTreeSet<String>>,
) {
    for (marker, transform) in &placed {
        let pose = Pose {
            center: transform.translation.to_array(),
            rotation: Some(rotation_degrees(transform.rotation)),
        };
        match scene_logic.place(&marker.object, pose) {
            Ok(()) => {
                refused.remove(&marker.object);
            }
            Err(error) => {
                if refused.insert(marker.object.clone()) {
                    steelgum_platform::log::error(format_args!(
                        "Steelgum runner: could not place a game-moved object: {}",
                        ErrorChain(&error)
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "placement_tests.rs"]
mod tests;

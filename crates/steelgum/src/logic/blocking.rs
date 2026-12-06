//! The collision layers objects block in play. An object blocks what the
//! scene authored in its `blocks` until the game changes it, such as a
//! door it opens without a mover, a gate it unlocks or a body that falls
//! and stops blocking shots. [`super::Logic`] is the one owner: games,
//! collider following and camera probes all read the layers through
//! [`super::Logic::blocks`].

use std::collections::{BTreeMap, BTreeSet};

use crate::{CollisionLayer, CollisionLayers, Scene};

/// Why the game cannot change the layers an object blocks.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BlocksError {
    #[error("{0:?} is not an object in this scene")]
    UnknownObject(String),
    #[error(
        "{0:?} is a destructible structure piece, which must keep blocking movement to be simulated"
    )]
    StructurePiece(String),
}

/// Every object's authored layers and the ones the game changed.
#[derive(Clone, Debug)]
pub(super) struct Blocking {
    authored: BTreeMap<String, CollisionLayers>,
    pieces: BTreeSet<String>,
    changed: BTreeMap<String, CollisionLayers>,
}

impl Blocking {
    pub(super) fn new(scene: &Scene) -> Self {
        Self {
            authored: scene
                .objects()
                .iter()
                .map(|object| (object.id.clone(), object.blocks))
                .collect(),
            pieces: scene
                .objects()
                .iter()
                .filter(|object| super::in_structure(scene, &object.id))
                .map(|object| object.id.clone())
                .collect(),
            changed: BTreeMap::new(),
        }
    }

    pub(super) fn get(&self, id: &str, authored: CollisionLayers) -> CollisionLayers {
        self.changed.get(id).copied().unwrap_or(authored)
    }

    pub(super) fn set(&mut self, id: &str, layers: CollisionLayers) -> Result<(), BlocksError> {
        if !self.authored.contains_key(id) {
            return Err(BlocksError::UnknownObject(id.to_owned()));
        }
        if self.pieces.contains(id) && !layers.contains(CollisionLayer::Movement) {
            return Err(BlocksError::StructurePiece(id.to_owned()));
        }
        self.changed.insert(id.to_owned(), layers);
        Ok(())
    }

    pub(super) fn changed(&self) -> impl Iterator<Item = (&str, CollisionLayers)> {
        self.changed
            .iter()
            .map(|(id, layers)| (id.as_str(), *layers))
    }
}

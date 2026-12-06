//! The collision layers each collider blocks, kept in its user data so a
//! query filter reads them without a lookup. A collider that does not block
//! `movement` is a sensor, so simulated bodies pass through it.

use rapier3d::prelude::{Collider, ColliderBuilder};
use steelgum::{CollisionLayer, CollisionLayers};

/// A collider built to block `layers`.
pub(crate) fn blocking(builder: ColliderBuilder, layers: CollisionLayers) -> ColliderBuilder {
    builder
        .user_data(u128::from(layers.bits()))
        .sensor(!layers.contains(CollisionLayer::Movement))
}

/// Make an existing collider block `layers`.
pub(crate) fn set(collider: &mut Collider, layers: CollisionLayers) {
    collider.user_data = u128::from(layers.bits());
    collider.set_sensor(!layers.contains(CollisionLayer::Movement));
}

/// Whether the collider blocks `layer`.
pub(crate) fn blocks(collider: &Collider, layer: CollisionLayer) -> bool {
    collider.user_data & u128::from(CollisionLayers::of(&[layer]).bits()) != 0
}

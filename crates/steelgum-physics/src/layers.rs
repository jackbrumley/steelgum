//! The collision layers each collider blocks, kept in its user data so a
//! query filter reads them without a lookup. A collider is a sensor only
//! when it blocks nothing. Simulated bodies collide through the collision
//! groups: a collider is a member of the groups of the layers it blocks,
//! and two colliders touch only when both are members of `bodies`, so a
//! loose piece falls through a railing that blocks only `movement`.

use rapier3d::prelude::{Collider, ColliderBuilder, Group, InteractionGroups, InteractionTestMode};
use steelgum::{CollisionLayer, CollisionLayers};

/// A collider built to block `layers`.
pub(crate) fn blocking(builder: ColliderBuilder, layers: CollisionLayers) -> ColliderBuilder {
    builder
        .user_data(u128::from(layers.bits()))
        .sensor(layers.is_empty())
        .collision_groups(groups(layers))
}

/// Make an existing collider block `layers`.
pub(crate) fn set(collider: &mut Collider, layers: CollisionLayers) {
    collider.user_data = u128::from(layers.bits());
    collider.set_sensor(layers.is_empty());
    collider.set_collision_groups(groups(layers));
}

/// The groups of a collider that blocks `layers`: a member of each layer's
/// group, touching only members of the `bodies` group.
fn groups(layers: CollisionLayers) -> InteractionGroups {
    let bodies = CollisionLayers::of(&[CollisionLayer::Bodies]);
    InteractionGroups::new(
        Group::from_bits_truncate(u32::from(layers.bits())),
        Group::from_bits_truncate(u32::from(bodies.bits())),
        InteractionTestMode::And,
    )
}

/// Whether the collider blocks `layer`.
pub(crate) fn blocks(collider: &Collider, layer: CollisionLayer) -> bool {
    collider.user_data & u128::from(CollisionLayers::of(&[layer]).bits()) != 0
}

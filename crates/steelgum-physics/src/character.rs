//! Character bodies moving through scene colliders.
//!
//! A body is a `steelgum::character::Body`: a capsule or box shape, its
//! feet in world space and its facing. Each query names the collision
//! layer it moves on, usually [`CollisionLayer::Movement`], and takes a
//! [`ColliderFilter`], so a game can move through everything that blocks
//! the layer, test against loose structure pieces only, or pass through
//! objects it names.
//! [`CharacterQueries`] gives `steelgum::character::CharacterMotor` these
//! queries; the motor owns speed, gravity, jumping, stances and traversal,
//! and this module only resolves collisions, so the same rules run headless.

use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d::math::Rotation;
use rapier3d::parry::query::ShapeCastOptions;
use rapier3d::prelude::{
    Capsule, Collider, ColliderHandle, Cuboid, Pose, QueryFilter, Shape, Vector,
};
use steelgum::CollisionLayer;
use steelgum::character::{Body, BodyMove, BodyShape, CharacterWorld, GroundContact, MoveLimits};

use super::SceneColliders;

/// Clearance ignored by [`SceneColliders::character_fits`], in metres.
const FIT_SKIN: f32 = 0.01;
/// How far below the feet the ground under a grounded body is looked for.
const GROUND_PROBE: f32 = 0.05;

/// Which colliders a character query sees.
#[derive(Clone, Copy)]
pub enum ColliderFilter<'a> {
    /// Every collider that blocks the query's layer.
    All,
    /// Only structure pieces that have broken loose: debris.
    LoosePieces,
    /// Every collider except the objects `skip` names, such as the
    /// character's own object or a pass-through platform.
    Skip(&'a dyn Fn(&str) -> bool),
}

impl SceneColliders {
    /// Whether a collider blocks `layer` and passes the filter.
    fn passes(
        &self,
        layer: CollisionLayer,
        filter: ColliderFilter<'_>,
        handle: ColliderHandle,
        collider: &Collider,
    ) -> bool {
        if !super::layers::blocks(collider, layer) {
            return false;
        }
        match filter {
            ColliderFilter::All => true,
            ColliderFilter::LoosePieces => self.is_loose_piece(handle),
            ColliderFilter::Skip(skip) => !skip(&self.ids[&handle]),
        }
    }

    /// Move a body by `desired` metres this tick, resolving collisions
    /// with the objects that block `layer`: sliding along walls, walking up steps (loose debris included) and
    /// slopes within `limits` and snapping down onto the ground below.
    /// Include gravity in `desired` when the body is airborne. `seconds`
    /// is the tick length, used for slope sliding.
    pub fn move_character(
        &self,
        layer: CollisionLayer,
        body: Body,
        desired: [f32; 3],
        limits: MoveLimits,
        seconds: f32,
        filter: ColliderFilter<'_>,
    ) -> BodyMove {
        let (shape, pose) = collision_shape(body);
        let min_width = body.shape.half_extents()[0].min(body.shape.half_extents()[2]);
        let controller = KinematicCharacterController {
            autostep: Some(CharacterAutostep {
                max_height: CharacterLength::Absolute(limits.max_step),
                min_width: CharacterLength::Absolute(min_width),
                include_dynamic_bodies: true,
            }),
            max_slope_climb_angle: limits.max_slope_degrees.to_radians(),
            min_slope_slide_angle: limits.max_slope_degrees.to_radians(),
            snap_to_ground: Some(CharacterLength::Absolute(limits.snap_to_ground)),
            ..KinematicCharacterController::default()
        };
        let keep = |handle: ColliderHandle, collider: &Collider| {
            self.passes(layer, filter, handle, collider)
        };
        let query = QueryFilter::default().predicate(&keep);
        let mut touched = Vec::new();
        let movement = controller.move_shape(
            seconds,
            &self.world.query_pipeline_with_filter(query),
            &*shape,
            &pose,
            Vector::from_array(desired),
            |collision| {
                let id = &self.ids[&collision.handle];
                if !touched.contains(id) {
                    touched.push(id.clone());
                }
            },
        );
        let feet = (Vector::from_array(body.feet) + movement.translation).to_array();
        let ground = if movement.grounded {
            self.ground_under(layer, body.at(feet), filter)
        } else {
            None
        };
        BodyMove {
            feet,
            grounded: movement.grounded,
            ground,
            touched,
        }
    }

    /// The object right under a body's feet, and the gap down to it.
    fn ground_under(
        &self,
        layer: CollisionLayer,
        body: Body,
        filter: ColliderFilter<'_>,
    ) -> Option<GroundContact> {
        let (shape, pose) = collision_shape(body);
        let keep = |handle: ColliderHandle, collider: &Collider| {
            self.passes(layer, filter, handle, collider)
        };
        let query = QueryFilter::default().predicate(&keep);
        let (handle, hit) = self.world.query_pipeline_with_filter(query).cast_shape(
            &pose,
            Vector::NEG_Y,
            &*shape,
            ShapeCastOptions::with_max_time_of_impact(GROUND_PROBE),
        )?;
        Some(GroundContact {
            id: self.ids[&handle].clone(),
            gap: hit.time_of_impact,
        })
    }

    /// Whether a body fits where it is without overlapping a collider that
    /// blocks `layer` and that the filter keeps. Use it for spawn clearance and before changing stance.
    /// A 1 cm skin means resting on the floor or touching a wall still fits.
    pub fn character_fits(
        &self,
        layer: CollisionLayer,
        body: Body,
        filter: ColliderFilter<'_>,
    ) -> bool {
        self.character_overlaps(layer, body, filter).is_empty()
    }

    /// The objects a body overlaps, ignoring the same 1 cm skin as
    /// [`Self::character_fits`], sorted by ID. With
    /// [`ColliderFilter::LoosePieces`] it lists the debris in the way.
    pub fn character_overlaps(
        &self,
        layer: CollisionLayer,
        body: Body,
        filter: ColliderFilter<'_>,
    ) -> Vec<String> {
        let [x, y, z] = body.feet;
        let inner = Body {
            shape: body.shape.shrunk(FIT_SKIN),
            feet: [x, y + FIT_SKIN, z],
            yaw_degrees: body.yaw_degrees,
        };
        let (shape, pose) = collision_shape(inner);
        let keep = |handle: ColliderHandle, collider: &Collider| {
            self.passes(layer, filter, handle, collider)
        };
        let query = QueryFilter::default().predicate(&keep);
        let mut overlaps: Vec<String> = self
            .world
            .query_pipeline_with_filter(query)
            .intersect_shape(pose, &*shape)
            .map(|(handle, _)| self.ids[&handle].clone())
            .collect();
        overlaps.sort();
        overlaps
    }

    /// How far a body travels along `direction` before it touches a
    /// collider that blocks `layer` and that the filter keeps, within `max_distance`. A body that starts
    /// touching one returns zero; a zero direction returns `None`.
    pub fn cast_character(
        &self,
        layer: CollisionLayer,
        body: Body,
        direction: [f32; 3],
        max_distance: f32,
        filter: ColliderFilter<'_>,
    ) -> Option<f32> {
        let direction = Vector::from_array(direction).normalize_or_zero();
        if direction == Vector::ZERO {
            return None;
        }
        let (shape, pose) = collision_shape(body);
        let keep = |handle: ColliderHandle, collider: &Collider| {
            self.passes(layer, filter, handle, collider)
        };
        let query = QueryFilter::default().predicate(&keep);
        let (_, hit) = self.world.query_pipeline_with_filter(query).cast_shape(
            &pose,
            direction,
            &*shape,
            ShapeCastOptions::with_max_time_of_impact(max_distance),
        )?;
        Some(hit.time_of_impact)
    }
}

/// A body's shape and pose in Rapier's terms: centred on the body and
/// turned to its facing.
fn collision_shape(body: Body) -> (Box<dyn Shape>, Pose) {
    let [x, y, z] = body.center();
    let rotation = Rotation::from_rotation_y(body.yaw_degrees.to_radians());
    let pose = Pose::from_parts(Vector::new(x, y, z), rotation);
    let shape: Box<dyn Shape> = match body.shape {
        BodyShape::Capsule { height, radius } => {
            Box::new(Capsule::new_y((height / 2. - radius).max(0.), radius))
        }
        BodyShape::Box { size } => Box::new(Cuboid::new(Vector::from_array(size) / 2.)),
    };
    (shape, pose)
}

/// The queries a `CharacterMotor` moves through: a collider set seen on
/// one collision layer through a filter.
#[derive(Clone, Copy)]
pub struct CharacterQueries<'a> {
    pub colliders: &'a SceneColliders,
    /// The layer the body moves on, usually [`CollisionLayer::Movement`].
    pub layer: CollisionLayer,
    pub filter: ColliderFilter<'a>,
}

impl CharacterWorld for CharacterQueries<'_> {
    fn move_body(
        &self,
        body: Body,
        desired: [f32; 3],
        limits: MoveLimits,
        seconds: f32,
    ) -> BodyMove {
        self.colliders
            .move_character(self.layer, body, desired, limits, seconds, self.filter)
    }

    fn body_fits(&self, body: Body) -> bool {
        self.colliders.character_fits(self.layer, body, self.filter)
    }

    fn cast_body(&self, body: Body, direction: [f32; 3], max_distance: f32) -> Option<f32> {
        self.colliders
            .cast_character(self.layer, body, direction, max_distance, self.filter)
    }

    fn cast_ray(&self, origin: [f32; 3], direction: [f32; 3], max_distance: f32) -> Option<f32> {
        let skip = |id: &str| match self.filter {
            ColliderFilter::All => false,
            ColliderFilter::LoosePieces => !self.colliders.is_loose_id(id),
            ColliderFilter::Skip(skip) => skip(id),
        };
        self.colliders
            .cast_ray(self.layer, origin, direction, max_distance, skip)
            .map(|hit| hit.distance)
    }
}

#[cfg(test)]
#[path = "character_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "character_motor_tests.rs"]
mod motor_tests;

#[cfg(test)]
#[path = "character_far_tests.rs"]
mod far_tests;

#[cfg(test)]
#[path = "character_cost_tests.rs"]
mod cost_tests;

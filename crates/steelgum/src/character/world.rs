//! The collision queries the motor asks of the world it moves through.
//!
//! The motor has no physics of its own. A physics crate implements
//! [`CharacterWorld`] over its colliders (`steelgum-physics` does it for
//! scene colliders), and tests can implement it over anything simpler.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How far from the origin, in metres along each axis, characters are
/// built to move exactly as they do at the origin. Positions are `f32`.
pub const WORLD_EXTENT: f32 = 8192.;
/// The spacing between neighbouring `f32` positions at [`WORLD_EXTENT`],
/// about 1 mm. Every motor tolerance on a position is a multiple of it,
/// so rounding at the edge of the world never reads as movement, contact
/// or a ceiling.
pub const POSITION_QUANTUM: f32 = WORLD_EXTENT * f32::EPSILON;

/// The collision shape of a stance, standing on its feet.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BodyShape {
    /// An upright capsule: a person standing or crouching.
    Capsule {
        /// From the feet to the top of the head, in metres.
        #[schemars(range(min = 0.05, max = 20))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        height: f32,
        /// Must be less than half the height, in metres.
        #[schemars(range(min = 0.01, max = 10))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        radius: f32,
    },
    /// A box that turns with the character: a prone body, a crate, a vehicle.
    Box {
        /// Width, height and depth along the facing, in metres.
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        size: [f32; 3],
    },
}

impl BodyShape {
    /// From the feet to the top, in metres.
    pub fn height(self) -> f32 {
        match self {
            Self::Capsule { height, .. } => height,
            Self::Box { size } => size[1],
        }
    }

    /// Half the shape's width, height and depth in its own frame, in metres.
    pub fn half_extents(self) -> [f32; 3] {
        match self {
            Self::Capsule { height, radius } => [radius, height / 2., radius],
            Self::Box { size } => size.map(|side| side / 2.),
        }
    }

    /// How far the shape reaches ahead of its centre along the facing.
    pub fn reach_ahead(self) -> f32 {
        self.half_extents()[2]
    }

    /// The same shape `amount` metres smaller on every side, for fit
    /// checks that ignore resting contact.
    pub fn shrunk(self, amount: f32) -> Self {
        match self {
            Self::Capsule { height, radius } => Self::Capsule {
                height: height - 2. * amount,
                radius: radius - amount,
            },
            Self::Box { size } => Self::Box {
                size: size.map(|side| side - 2. * amount),
            },
        }
    }
}

/// A body in the world: its shape, where its feet are and which way it faces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub shape: BodyShape,
    /// The bottom centre of the shape, in world space.
    pub feet: [f32; 3],
    /// The facing about the vertical axis: 0 looks towards -Z, 90 towards -X.
    /// A box turns with it; a capsule looks the same either way.
    pub yaw_degrees: f32,
}

impl Body {
    /// The centre of the shape in world space.
    pub fn center(&self) -> [f32; 3] {
        let [x, y, z] = self.feet;
        [x, y + self.shape.height() / 2., z]
    }

    /// The same body with its feet somewhere else.
    pub fn at(self, feet: [f32; 3]) -> Self {
        Self { feet, ..self }
    }
}

/// What a body may walk up and how it keeps to the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveLimits {
    /// The tallest step walked up without jumping, in metres.
    pub max_step: f32,
    /// The steepest slope walked up, in degrees.
    pub max_slope_degrees: f32,
    /// How far the body drops to stay on the ground over a small ledge or
    /// down a slope, in metres.
    pub snap_to_ground: f32,
}

/// Where a body ended up after one move.
#[derive(Clone, Debug, PartialEq)]
pub struct BodyMove {
    /// The new feet position.
    pub feet: [f32; 3],
    /// Whether the body stands on ground after the move.
    pub grounded: bool,
    /// What the body stands on, when grounded and the object is found.
    pub ground: Option<GroundContact>,
    /// Stable IDs of the objects touched while moving, in contact order
    /// without repeats.
    pub touched: Vec<String>,
}

/// The object under a grounded body and how far below the feet it is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundContact {
    /// The stable ID of the object.
    pub id: String,
    /// The gap from the feet down to the object's surface, in metres. A
    /// collision solver rests a body a small offset above the ground, so a
    /// body posed from the feet floats by this much.
    pub gap: f32,
}

/// The collision queries a [`super::CharacterMotor`] needs. Every query
/// sees the same colliders, so a body that fits also moves.
pub trait CharacterWorld {
    /// Move a body by `desired` metres, sliding along walls, walking up
    /// steps and slopes within `limits` and snapping down to the ground.
    /// `seconds` is the tick length.
    fn move_body(
        &self,
        body: Body,
        desired: [f32; 3],
        limits: MoveLimits,
        seconds: f32,
    ) -> BodyMove;

    /// Whether the body fits where it is without overlapping a collider.
    /// Resting on the floor or touching a wall still fits.
    fn body_fits(&self, body: Body) -> bool;

    /// How far the body travels along `direction` before it touches a
    /// collider, within `max_distance`.
    fn cast_body(&self, body: Body, direction: [f32; 3], max_distance: f32) -> Option<f32>;

    /// How far a ray travels from `origin` along `direction` before it hits
    /// a collider, within `max_distance`. A ray that starts inside one hits
    /// it at zero.
    fn cast_ray(&self, origin: [f32; 3], direction: [f32; 3], max_distance: f32) -> Option<f32>;
}

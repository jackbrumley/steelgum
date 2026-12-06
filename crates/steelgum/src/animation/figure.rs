//! The biped figure: seventeen named points that locomotion, inverse
//! kinematics and holds pose, before a rig map turns them into any
//! skeleton's joints.
//!
//! A figure stands in the character's own space: feet on the ground at the
//! origin, facing -Z, +X to its right, +Y up. Points on the body's left have
//! negative X. Segments join pairs of points; posing keeps the limb
//! segments' lengths.

use glam::Vec3;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A point of the biped figure.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum FigurePoint {
    Pelvis,
    LowerSpine,
    Chest,
    Neck,
    Head,
    ShoulderLeft,
    ElbowLeft,
    WristLeft,
    ShoulderRight,
    ElbowRight,
    WristRight,
    HipLeft,
    KneeLeft,
    AnkleLeft,
    HipRight,
    KneeRight,
    AnkleRight,
}

pub const POINT_COUNT: usize = 17;

impl FigurePoint {
    pub const ALL: [Self; POINT_COUNT] = [
        Self::Pelvis,
        Self::LowerSpine,
        Self::Chest,
        Self::Neck,
        Self::Head,
        Self::ShoulderLeft,
        Self::ElbowLeft,
        Self::WristLeft,
        Self::ShoulderRight,
        Self::ElbowRight,
        Self::WristRight,
        Self::HipLeft,
        Self::KneeLeft,
        Self::AnkleLeft,
        Self::HipRight,
        Self::KneeRight,
        Self::AnkleRight,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// A side of the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub const BOTH: [Self; 2] = [Self::Left, Self::Right];

    /// -1 on the left, +1 on the right: the sign of X on that side.
    pub fn sign(self) -> f32 {
        match self {
            Self::Left => -1.,
            Self::Right => 1.,
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }

    /// Shoulder, elbow and wrist on this side.
    pub fn arm(self) -> [FigurePoint; 3] {
        use FigurePoint::*;
        match self {
            Self::Left => [ShoulderLeft, ElbowLeft, WristLeft],
            Self::Right => [ShoulderRight, ElbowRight, WristRight],
        }
    }

    /// Hip, knee and ankle on this side.
    pub fn leg(self) -> [FigurePoint; 3] {
        use FigurePoint::*;
        match self {
            Self::Left => [HipLeft, KneeLeft, AnkleLeft],
            Self::Right => [HipRight, KneeRight, AnkleRight],
        }
    }
}

/// A segment between two figure points, which a rig map's joints follow.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Segment {
    /// Pelvis to lower spine.
    Pelvis,
    /// Lower spine to chest.
    Spine,
    /// Chest to neck.
    Chest,
    /// Neck to head.
    Head,
    CollarLeft,
    UpperArmLeft,
    ForearmLeft,
    CollarRight,
    UpperArmRight,
    ForearmRight,
    HipLeft,
    ThighLeft,
    ShinLeft,
    HipRight,
    ThighRight,
    ShinRight,
}

pub const SEGMENT_COUNT: usize = 16;

impl Segment {
    pub const ALL: [Self; SEGMENT_COUNT] = [
        Self::Pelvis,
        Self::Spine,
        Self::Chest,
        Self::Head,
        Self::CollarLeft,
        Self::UpperArmLeft,
        Self::ForearmLeft,
        Self::CollarRight,
        Self::UpperArmRight,
        Self::ForearmRight,
        Self::HipLeft,
        Self::ThighLeft,
        Self::ShinLeft,
        Self::HipRight,
        Self::ThighRight,
        Self::ShinRight,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// The segment's start and end points.
    pub fn ends(self) -> [FigurePoint; 2] {
        use FigurePoint::*;
        match self {
            Self::Pelvis => [Pelvis, LowerSpine],
            Self::Spine => [LowerSpine, Chest],
            Self::Chest => [Chest, Neck],
            Self::Head => [Neck, Head],
            Self::CollarLeft => [Chest, ShoulderLeft],
            Self::UpperArmLeft => [ShoulderLeft, ElbowLeft],
            Self::ForearmLeft => [ElbowLeft, WristLeft],
            Self::CollarRight => [Chest, ShoulderRight],
            Self::UpperArmRight => [ShoulderRight, ElbowRight],
            Self::ForearmRight => [ElbowRight, WristRight],
            Self::HipLeft => [Pelvis, HipLeft],
            Self::ThighLeft => [HipLeft, KneeLeft],
            Self::ShinLeft => [KneeLeft, AnkleLeft],
            Self::HipRight => [Pelvis, HipRight],
            Self::ThighRight => [HipRight, KneeRight],
            Self::ShinRight => [KneeRight, AnkleRight],
        }
    }

    /// Whether the segment turns with the hips rather than the shoulders,
    /// so the hips can turn under a square torso.
    pub fn turns_with_hips(self) -> bool {
        matches!(
            self,
            Self::Pelvis | Self::ThighLeft | Self::ShinLeft | Self::ThighRight | Self::ShinRight
        )
    }

    pub fn upper_arm(side: Side) -> Self {
        match side {
            Side::Left => Self::UpperArmLeft,
            Side::Right => Self::UpperArmRight,
        }
    }

    pub fn forearm(side: Side) -> Self {
        match side {
            Side::Left => Self::ForearmLeft,
            Side::Right => Self::ForearmRight,
        }
    }

    pub fn thigh(side: Side) -> Self {
        match side {
            Side::Left => Self::ThighLeft,
            Side::Right => Self::ThighRight,
        }
    }

    pub fn shin(side: Side) -> Self {
        match side {
            Side::Left => Self::ShinLeft,
            Side::Right => Self::ShinRight,
        }
    }
}

/// A posed figure: one position per [`FigurePoint`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Figure {
    pub points: [Vec3; POINT_COUNT],
}

impl std::ops::Index<FigurePoint> for Figure {
    type Output = Vec3;

    fn index(&self, point: FigurePoint) -> &Vec3 {
        &self.points[point.index()]
    }
}

impl std::ops::IndexMut<FigurePoint> for Figure {
    fn index_mut(&mut self, point: FigurePoint) -> &mut Vec3 {
        &mut self.points[point.index()]
    }
}

impl Figure {
    pub fn length(&self, segment: Segment) -> f32 {
        let [start, end] = segment.ends();
        self[start].distance(self[end])
    }

    /// Each point moved by `share` of the way toward `other`.
    pub fn lerp(&self, other: &Self, share: f32) -> Self {
        Self {
            points: std::array::from_fn(|index| {
                self.points[index].lerp(other.points[index], share)
            }),
        }
    }

    /// The figure turned by `yaw` radians about +Y and moved to `base`, as
    /// a body's facing and ground point place it in the world.
    pub fn placed(&self, base: Vec3, yaw: f32) -> Self {
        Self {
            points: self.points.map(|point| base + turn(point, yaw)),
        }
    }
}

/// Turns an offset about +Y by `yaw` radians: positive turns -Z toward -X,
/// to the body's left.
pub fn turn(offset: Vec3, yaw: f32) -> Vec3 {
    let (sin, cos) = yaw.sin_cos();
    Vec3::new(
        offset.x * cos + offset.z * sin,
        offset.y,
        -offset.x * sin + offset.z * cos,
    )
}

/// A digit of a hand.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Digit {
    Thumb,
    Index,
    Middle,
    Ring,
    Little,
}

impl Digit {
    pub const ALL: [Self; 5] = [
        Self::Thumb,
        Self::Index,
        Self::Middle,
        Self::Ring,
        Self::Little,
    ];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// How far each digit curls toward the palm at each knuckle, in degrees.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Curl {
    #[schemars(range(min = -90, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub thumb: f32,
    #[schemars(range(min = -90, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub index: f32,
    #[schemars(range(min = -90, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub middle: f32,
    #[schemars(range(min = -90, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub ring: f32,
    #[schemars(range(min = -90, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub little: f32,
}

impl Curl {
    /// Every digit straight, as a skeleton's rest pose holds it.
    pub const STRAIGHT: Self = Self {
        thumb: 0.,
        index: 0.,
        middle: 0.,
        ring: 0.,
        little: 0.,
    };

    pub fn degrees(&self, digit: Digit) -> f32 {
        match digit {
            Digit::Thumb => self.thumb,
            Digit::Index => self.index,
            Digit::Middle => self.middle,
            Digit::Ring => self.ring,
            Digit::Little => self.little,
        }
    }
}

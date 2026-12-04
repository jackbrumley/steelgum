//! Where objects are in play. An object stays where the scene places it,
//! travels with its mover, or goes where the game puts it, such as a
//! vehicle the player drives. [`super::Logic`] is the one owner of these
//! places: triggers, interactions, collider following and mesh placement
//! all read them through [`super::Logic::pose`] and [`super::Logic::poses`].

use crate::SceneObject;
use crate::scene_rotation::{self, Matrix};

/// An object's place in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The centre of the object's box in world space, in metres.
    pub center: [f32; 3],
    /// Degrees about X, Y and Z in the scene format's order (yaw, then
    /// pitch, then roll), or `None` for a box on the world axes.
    pub rotation: Option<[f32; 3]>,
}

impl Pose {
    /// Where the scene places the object.
    pub fn authored(object: &SceneObject) -> Self {
        Self {
            center: object.center,
            rotation: object.rotation,
        }
    }

    /// The rotation matrix, whose columns are the object's axes in world space.
    pub fn rotation_matrix(&self) -> Matrix {
        self.rotation
            .map_or(scene_rotation::IDENTITY, scene_rotation::matrix)
    }

    /// The size of the world-axis box that encloses a box of `size` in this pose.
    pub fn world_extent(&self, size: [f32; 3]) -> [f32; 3] {
        scene_rotation::extent(size, self.rotation)
    }

    fn is_finite(&self) -> bool {
        self.center.iter().all(|value| value.is_finite())
            && self
                .rotation
                .is_none_or(|rotation| rotation.iter().all(|value| value.is_finite()))
    }
}

/// Why the game cannot place an object.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PlaceError {
    #[error("{0:?} is not an object in this scene")]
    UnknownObject(String),
    #[error("{0:?} has a mover, which scene logic moves, so the game cannot place it too")]
    MoverDriven(String),
    #[error("{0:?} is a destructible structure piece, which moves only by physics")]
    StructurePiece(String),
    #[error("the place given for {0:?} is not a finite centre and rotation")]
    NotFinite(String),
}

/// What the game may do with an object that has no mover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Placeable {
    Yes,
    StructurePiece,
}

/// Check a placement before the logic records it. `placeable` is `None`
/// for an ID that names no object without a mover; `has_mover` tells the
/// two apart.
pub(super) fn check(
    id: &str,
    pose: &Pose,
    placeable: Option<Placeable>,
    has_mover: bool,
) -> Result<(), PlaceError> {
    match placeable {
        _ if has_mover => Err(PlaceError::MoverDriven(id.to_owned())),
        None => Err(PlaceError::UnknownObject(id.to_owned())),
        Some(Placeable::StructurePiece) => Err(PlaceError::StructurePiece(id.to_owned())),
        Some(Placeable::Yes) if !pose.is_finite() => Err(PlaceError::NotFinite(id.to_owned())),
        Some(Placeable::Yes) => Ok(()),
    }
}

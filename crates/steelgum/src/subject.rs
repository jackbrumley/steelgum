//! The body that scene logic and interactions follow: the player, or the
//! viewer's camera in a game without one.
//!
//! A runner reads it from the game each fixed tick. Triggers test whether
//! it is inside them, doors stay open while it stands in their way, and
//! interactions measure their reach and facing from it.

use glam::Vec3;

use crate::SceneObject;
use crate::logic::Pose;

/// A box-shaped body at a position, facing a direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subject {
    /// The centre of the body in world space, in metres.
    pub center: [f32; 3],
    /// Half the body's width, height and depth, in metres. Zero is a point.
    pub half_extents: [f32; 3],
    /// The direction the subject looks. It need not be normalised; a zero
    /// vector faces nowhere, and only interactions without a facing cone
    /// are in reach.
    pub facing: [f32; 3],
}

impl Subject {
    /// Whether the body overlaps an object's box in `pose`. A rotated
    /// object is tested by its world-aligned bounds, as footprints are.
    pub fn overlaps(&self, object: &SceneObject, pose: Pose) -> bool {
        let extent = pose.world_extent(object.size);
        (0..3).all(|axis| {
            (self.center[axis] - pose.center[axis]).abs()
                < extent[axis] / 2. + self.half_extents[axis]
        })
    }

    /// The distance from the body's centre to the nearest point of an
    /// object's box in `pose`, along its own rotated axes. Zero inside the box.
    pub fn distance_to(&self, object: &SceneObject, pose: Pose) -> f32 {
        let offset = Vec3::from_array(self.center) - Vec3::from_array(pose.center);
        let matrix = pose.rotation_matrix();
        let outside = (0..3).map(|local| {
            // The rotation matrix's columns are the object's axes in world space.
            let axis = Vec3::new(matrix[0][local], matrix[1][local], matrix[2][local]);
            (offset.dot(axis).abs() - object.size[local] / 2.).max(0.)
        });
        outside
            .map(|distance| distance * distance)
            .sum::<f32>()
            .sqrt()
    }

    /// The angle in degrees between the subject's facing and the direction
    /// to `point`, or `None` when the subject faces nowhere or stands on it.
    pub fn angle_to(&self, point: [f32; 3]) -> Option<f32> {
        let facing = Vec3::from_array(self.facing).try_normalize()?;
        let direction =
            (Vec3::from_array(point) - Vec3::from_array(self.center)).try_normalize()?;
        Some(facing.dot(direction).clamp(-1., 1.).acos().to_degrees())
    }
}

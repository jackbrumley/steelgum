//! The body that scene logic and interactions follow: the player, or the
//! viewer's camera in a game without one.
//!
//! A runner reads it from the game each fixed tick. Triggers test whether
//! its box is inside them, doors stay open while it stands in their way,
//! and interactions measure their reach from its box and their facing from
//! its centre.

use glam::Vec3;

use crate::SceneObject;
use crate::logic::Pose;

/// A box-shaped body at a position, facing a direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Subject {
    /// The centre of the body in world space, in metres.
    pub center: [f32; 3],
    /// Half the body's width, height and depth along the world axes, in
    /// metres. Zero is a point.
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

    /// The gap between the body's box and an object's box in `pose`, in
    /// metres: zero when they touch or overlap. It is measured along the
    /// object's own rotated axes, with the body's box enclosed along each
    /// of them, so a standing and a prone body beside a floor pad reach it
    /// from the same floor distance. For an object on the world axes it is
    /// the exact distance between the two boxes; for a rotated one it can
    /// read a little short near the corners.
    pub fn distance_to(&self, object: &SceneObject, pose: Pose) -> f32 {
        let offset = Vec3::from_array(self.center) - Vec3::from_array(pose.center);
        let matrix = pose.rotation_matrix();
        let half = Vec3::from_array(self.half_extents);
        let outside = (0..3).map(|local| {
            // The rotation matrix's columns are the object's axes in world space.
            let axis = Vec3::new(matrix[0][local], matrix[1][local], matrix[2][local]);
            // How far the body's box reaches along this axis from its centre.
            let reach = axis.abs().dot(half);
            (offset.dot(axis).abs() - object.size[local] / 2. - reach).max(0.)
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

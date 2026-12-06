//! Rotated boxes: the rotation matrix and the world-space extent.
//!
//! A rotation `[x, y, z]` in degrees means yaw `y` about the world Y axis,
//! then pitch `x` about the yawed X axis, then roll `z` about the box's own
//! Z axis: the matrix `Ry · Rx · Rz`. Renderers use the same order, which
//! Bevy calls `EulerRot::YXZ`. Rotating a group about Y adds to each
//! member's yaw and keeps its pitch and roll.

use crate::SceneObject;

/// A row-major 3 × 3 rotation matrix.
pub type Matrix = [[f32; 3]; 3];

pub const IDENTITY: Matrix = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

/// The matrix for a rotation in degrees.
pub fn matrix(rotation: [f32; 3]) -> Matrix {
    let [pitch, yaw, roll] = rotation.map(f32::to_radians);
    let (sx, cx) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let (sz, cz) = roll.sin_cos();
    let ry = [[cy, 0., sy], [0., 1., 0.], [-sy, 0., cy]];
    let rx = [[1., 0., 0.], [0., cx, -sx], [0., sx, cx]];
    let rz = [[cz, -sz, 0.], [sz, cz, 0.], [0., 0., 1.]];
    multiply(multiply(ry, rx), rz)
}

/// The size of the world-axis box that encloses a box of `size` turned by
/// `rotation` in degrees.
pub fn extent(size: [f32; 3], rotation: Option<[f32; 3]>) -> [f32; 3] {
    let Some(rotation) = rotation else {
        return size;
    };
    let rotation = matrix(rotation);
    std::array::from_fn(|axis| {
        (0..3)
            .map(|local| rotation[axis][local].abs() * size[local])
            .sum()
    })
}

fn multiply(a: Matrix, b: Matrix) -> Matrix {
    std::array::from_fn(|row| {
        std::array::from_fn(|column| (0..3).map(|k| a[row][k] * b[k][column]).sum())
    })
}

/// Rotate `point` about the vertical axis through `pivot` (X and Z) by `degrees`.
pub fn yaw_about(point: [f32; 3], pivot: [f32; 2], degrees: f32) -> [f32; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (x, z) = (point[0] - pivot[0], point[2] - pivot[1]);
    [
        pivot[0] + cos * x + sin * z,
        point[1],
        pivot[1] - sin * x + cos * z,
    ]
}

/// Wrap degrees into -180 to 180, so repeated turns keep small numbers.
pub fn wrap_degrees(degrees: f32) -> f32 {
    let wrapped = (degrees + 180.).rem_euclid(360.) - 180.;
    if wrapped == -180. { 180. } else { wrapped }
}

impl SceneObject {
    /// The rotation matrix, or the identity for an unrotated box.
    pub fn rotation_matrix(&self) -> Matrix {
        self.rotation.map_or(IDENTITY, matrix)
    }

    /// The size of the world-axis box that encloses the rotated box.
    pub fn world_extent(&self) -> [f32; 3] {
        extent(self.size, self.rotation)
    }

    /// True when the box is turned away from the world axes.
    pub fn is_rotated(&self) -> bool {
        self.rotation.is_some_and(|rotation| rotation != [0.; 3])
    }

    /// A world point in the box's own frame, centered on the box.
    pub fn to_local(&self, point: [f32; 3]) -> [f32; 3] {
        let rotation = self.rotation_matrix();
        let offset: [f32; 3] = std::array::from_fn(|axis| point[axis] - self.center[axis]);
        // The inverse of a rotation matrix is its transpose.
        std::array::from_fn(|local| {
            (0..3)
                .map(|axis| rotation[axis][local] * offset[axis])
                .sum()
        })
    }

    /// A direction in the box's own frame.
    pub fn direction_to_local(&self, direction: [f32; 3]) -> [f32; 3] {
        let rotation = self.rotation_matrix();
        std::array::from_fn(|local| {
            (0..3)
                .map(|axis| rotation[axis][local] * direction[axis])
                .sum()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5)
    }

    fn roof(rotation: [f32; 3]) -> SceneObject {
        serde_json::from_str(&format!(
            r#"{{"id":"roof","uuid":"01900000-0000-7000-8000-000000000001","center":[0,3,0],"size":[4,0.2,6],"color":[1,1,1],"blocks":["movement","camera","projectiles"],"rotation":{rotation:?}}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_pitched_roof_encloses_its_slope() {
        let flat = roof([0., 0., 0.]);
        assert!(!flat.is_rotated());
        assert_eq!(flat.world_extent(), [4., 0.2, 6.]);
        let pitched = roof([0., 0., 30.]);
        let extent = pitched.world_extent();
        let (sin, cos) = 30f32.to_radians().sin_cos();
        assert!(
            close(extent, [4. * cos + 0.2 * sin, 4. * sin + 0.2 * cos, 6.]),
            "{extent:?}"
        );
    }

    #[test]
    fn yaw_applies_before_pitch_and_roll() {
        // Yaw 90 turns local +X toward world -Z, as Bevy's EulerRot::YXZ does.
        let turned = matrix([0., 90., 0.]);
        let x_axis = [turned[0][0], turned[1][0], turned[2][0]];
        assert!(close(x_axis, [0., 0., -1.]), "{x_axis:?}");
        let object = roof([10., 90., 20.]);
        let local = object.to_local([1., 4., 2.]);
        let back: [f32; 3] = std::array::from_fn(|axis| {
            object.center[axis]
                + (0..3)
                    .map(|k| object.rotation_matrix()[axis][k] * local[k])
                    .sum::<f32>()
        });
        assert!(close(back, [1., 4., 2.]), "{back:?}");
    }

    #[test]
    fn group_yaw_matches_object_yaw() {
        let point = yaw_about([1., 2., 0.], [0., 0.], 90.);
        assert!(close(point, [0., 2., -1.]), "{point:?}");
        assert_eq!(wrap_degrees(270.), -90.);
        assert_eq!(wrap_degrees(-180.), 180.);
    }
}

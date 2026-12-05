//! A collision probe over boxes, such as a scene's solid objects where its
//! logic has them, for runners without a physics world.

use glam::{Mat3, Vec3};

use super::solve::CollisionProbe;
use crate::Scene;
use crate::logic::Logic;

/// One solid box: its centre, its rotation and half its size along its own axes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidBox {
    pub center: Vec3,
    /// The box's axes in world space, as the columns of a rotation.
    pub axes: Mat3,
    pub half_extents: Vec3,
}

/// Casts against a list of boxes. A sphere cast is a ray cast against each
/// box grown by the radius along its axes, which stops a little early near
/// edges and corners: the camera stays clear, never inside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoxProbe {
    boxes: Vec<SolidBox>,
}

impl BoxProbe {
    pub fn new(boxes: Vec<SolidBox>) -> Self {
        Self { boxes }
    }

    pub fn boxes(&self) -> &[SolidBox] {
        &self.boxes
    }

    /// The scene objects that block cameras, where its logic has them now:
    /// movers where they have travelled and objects the game placed.
    ///
    /// Every camera probe reads the scene through here. Today an object
    /// blocks cameras when it is `solid`; once scenes say per object what
    /// it blocks, this is the one place that reads it.
    pub fn camera_blockers(scene: &Scene, logic: &Logic) -> Self {
        let boxes = scene
            .objects()
            .iter()
            .filter(|object| blocks_cameras(object))
            .map(|object| {
                let pose = logic.pose(object);
                // The scene matrix is row-major; its columns are the box's axes.
                let axes = Mat3::from_cols_array_2d(&pose.rotation_matrix()).transpose();
                SolidBox {
                    center: Vec3::from_array(pose.center),
                    axes,
                    half_extents: Vec3::from_array(object.size) / 2.,
                }
            })
            .collect();
        Self { boxes }
    }
}

/// Whether a scene object stops a camera.
fn blocks_cameras(object: &crate::SceneObject) -> bool {
    object.solid
}

impl CollisionProbe for BoxProbe {
    fn clear_fraction(&self, from: Vec3, to: Vec3, radius: f32) -> f32 {
        self.boxes
            .iter()
            .filter_map(|solid| entry(solid, from, to, radius.max(0.)))
            .fold(1., f32::min)
    }
}

/// Where the segment from `from` to `to` enters the grown box, as a share
/// of the way, or `None` when it misses or starts inside.
fn entry(solid: &SolidBox, from: Vec3, to: Vec3, radius: f32) -> Option<f32> {
    // Work in the box's own frame, where it is axis-aligned.
    let inverse = solid.axes.transpose();
    let start = inverse * (from - solid.center);
    let path = inverse * (to - from);
    let half = solid.half_extents + Vec3::splat(radius);
    if start.abs().cmple(half).all() {
        return None;
    }
    let (mut enter, mut leave) = (0f32, 1f32);
    for axis in 0..3 {
        let (origin, step, extent) = (start[axis], path[axis], half[axis]);
        if step.abs() < f32::EPSILON {
            if origin.abs() > extent {
                return None;
            }
            continue;
        }
        let near = (-extent - origin) / step;
        let far = (extent - origin) / step;
        enter = enter.max(near.min(far));
        leave = leave.min(near.max(far));
        if enter > leave {
            return None;
        }
    }
    Some(enter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall() -> BoxProbe {
        BoxProbe::new(vec![SolidBox {
            center: Vec3::new(0., 1., 3.),
            axes: Mat3::IDENTITY,
            half_extents: Vec3::new(5., 2., 0.5),
        }])
    }

    #[test]
    fn a_ray_stops_where_it_meets_a_box() {
        let fraction = wall().clear_fraction(Vec3::ZERO, Vec3::new(0., 0., 5.), 0.);
        assert!((fraction - 0.5).abs() < 1e-5, "{fraction}");
    }

    #[test]
    fn a_sphere_stops_its_radius_earlier() {
        let fraction = wall().clear_fraction(Vec3::ZERO, Vec3::new(0., 0., 5.), 0.25);
        assert!((fraction - 0.45).abs() < 1e-5, "{fraction}");
    }

    #[test]
    fn a_miss_or_a_start_inside_is_clear() {
        let probe = wall();
        assert_eq!(
            probe.clear_fraction(Vec3::ZERO, Vec3::new(0., 0., -5.), 0.),
            1.
        );
        assert_eq!(
            probe.clear_fraction(Vec3::new(0., 1., 3.), Vec3::new(0., 1., 10.), 0.),
            1.
        );
    }

    #[test]
    fn a_scene_gives_its_camera_blockers_where_its_logic_has_them() {
        let scene = Scene::from_json(
            r#"{"version": 6, "objects": [
                {"id": "floor", "center": [0, -0.1, 0], "size": [10, 0.2, 10], "color": [1, 2, 3], "solid": false},
                {"id": "wall", "center": [0, 1, 3], "size": [10, 2, 1], "color": [1, 2, 3], "solid": true,
                 "rotation": [0, 90, 0]}
            ]}"#,
        )
        .expect("a scene");
        let logic = Logic::new(&scene).expect("scene logic");
        let probe = BoxProbe::camera_blockers(&scene, &logic);
        assert_eq!(probe.boxes().len(), 1);
        let wall = probe.boxes()[0];
        assert_eq!(wall.half_extents, Vec3::new(5., 1., 0.5));
        // A quarter turn of yaw points the wall's local X along world -Z.
        assert!((wall.axes * Vec3::X).distance(Vec3::NEG_Z) < 1e-5);
    }

    #[test]
    fn a_rotated_box_is_cast_along_its_own_axes() {
        // The wall turned a quarter about Y now runs along Z, across X.
        let probe = BoxProbe::new(vec![SolidBox {
            center: Vec3::new(3., 0., 0.),
            axes: Mat3::from_rotation_y(std::f32::consts::FRAC_PI_2),
            half_extents: Vec3::new(5., 2., 0.5),
        }]);
        let fraction = probe.clear_fraction(Vec3::ZERO, Vec3::new(5., 0., 0.), 0.);
        assert!((fraction - 0.5).abs() < 1e-5, "{fraction}");
    }
}

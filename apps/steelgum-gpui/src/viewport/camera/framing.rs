use glam::Vec3;

use super::{DEFAULT_DISTANCE, Orbit, View};

impl Orbit {
    pub(in crate::viewport) fn framed(view: &View) -> Self {
        let bounds = view
            .scene()
            .objects()
            .iter()
            .map(|object| {
                let center = Vec3::from_array(object.center);
                let half = Vec3::from_array(object.world_extent()) * 0.5;
                (center - half, center + half)
            })
            .reduce(|(min, max), (other_min, other_max)| (min.min(other_min), max.max(other_max)));
        Self {
            scene_frame: bounds
                .map(|(min, max)| ((min + max) * 0.5, ((max - min).length() * 0.5).max(1.))),
            ..Self::default()
        }
    }

    pub(in crate::viewport) fn at_scene_start(position: [f32; 3], yaw: f32, pitch: f32) -> Self {
        let mut orbit = Self {
            yaw: yaw.rem_euclid(360.).to_radians(),
            pitch: -pitch.to_radians(),
            ..Self::default()
        };
        // Place the orbit pivot ahead of the configured eye so orbiting still works.
        orbit.start_pivot = Some(Vec3::from_array(position) - orbit.direction() * DEFAULT_DISTANCE);
        orbit
    }
}

#[cfg(test)]
#[test]
fn scene_start_keeps_the_authored_eye_and_direction_in_narrow_and_wide_views() {
    use super::{CameraFrame, tests::demo_view};

    let view = demo_view(false);
    let position = [200., 2.19, 5.5];
    let orbit = Orbit::at_scene_start(position, 0., 0.);
    for size in [[450, 800], [1600, 820]] {
        let camera = CameraFrame::from_view(&view, orbit, size);
        assert!(
            camera
                .position
                .abs_diff_eq(Vec3::from_array(position), 0.0001)
        );
        assert!((camera.orientation * Vec3::NEG_Z).abs_diff_eq(Vec3::NEG_Z, 0.0001));
    }
    let angled = Orbit::at_scene_start(position, 90., 30.);
    let camera = CameraFrame::from_view(&view, angled, [450, 800]);
    assert!(
        (camera.orientation * Vec3::NEG_Z)
            .abs_diff_eq(Vec3::new(-30_f32.to_radians().cos(), 0.5, 0.), 0.0001)
    );
}

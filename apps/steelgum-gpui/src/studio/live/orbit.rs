//! The Asset Studio's camera: an orbit around a target point, without a
//! renderer, so its maths is tested headless.
//!
//! Yaw and pitch follow `steelgum_render`'s orbit views: yaw 0 looks at a
//! subject's front from −Z, yaw 90 at its left side from −X, and positive
//! pitch raises the camera. A camera an agent's render reported converts
//! back to the same orbit, so the live view starts exactly where the agent
//! looked.
//!
//! The orbit keeps the render's convention, but a new subject opens facing
//! the glTF front instead: model files face +Z, so [`GLTF_FRONT_YAW`] turns
//! the default view round to the side a model's author made its front.

use anyhow::{Result, ensure};
use glam::Vec3;

use crate::agent_activity::Camera;
use crate::studio::camera::{self, Bounds, Pose, Projection};
use crate::studio::request::{Orbit, View};

/// Degrees of yaw or pitch per pixel of drag.
const DEGREES_PER_PIXEL: f32 = 0.4;
/// Distance change per scroll line: below 1 zooms in.
const ZOOM_PER_LINE: f32 = 0.88;
const DISTANCE_RANGE: std::ops::RangeInclusive<f32> = 0.01..=10_000.;
/// The orbit yaw that looks at a glTF model's front. glTF puts a model's
/// front at +Z, opposite the −Z front of `steelgum_render`'s yaw 0.
pub(crate) const GLTF_FRONT_YAW: f32 = 180.;
/// Where a new subject is first seen from: in front of its glTF front, a
/// little to its left and above.
pub(crate) const DEFAULT_YAW: f32 = GLTF_FRONT_YAW + 35.;
pub(crate) const DEFAULT_PITCH: f32 = 12.;
/// Below this cosine of the pitch the camera looks straight up or down,
/// and its up vector, not its position, gives the yaw.
const VERTICAL: f32 = 1e-4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lens {
    Perspective {
        fov_y_degrees: f32,
    },
    /// Visible height in metres.
    Orthographic {
        height: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OrbitCamera {
    pub(crate) target: Vec3,
    pub(crate) yaw_degrees: f32,
    /// From −90 (below) to 90 (above).
    pub(crate) pitch_degrees: f32,
    /// Metres from the target to the eye.
    pub(crate) distance: f32,
    pub(crate) lens: Lens,
}

impl OrbitCamera {
    /// A perspective camera at the default angle that fits `bounds` in a
    /// view `aspect` wide over high, as `steelgum_render` fits a subject.
    pub(crate) fn framing(bounds: &Bounds, aspect: f32) -> Self {
        let mut camera = Self {
            target: Vec3::ZERO,
            yaw_degrees: DEFAULT_YAW,
            pitch_degrees: DEFAULT_PITCH,
            distance: 1.,
            lens: Lens::Perspective {
                fov_y_degrees: camera::FIELD_OF_VIEW_DEGREES,
            },
        };
        camera.frame(bounds, aspect);
        camera
    }

    /// Keep the angle and lens, and move to fit `bounds`.
    pub(crate) fn frame(&mut self, bounds: &Bounds, aspect: f32) {
        let pitch = self.pitch_degrees.clamp(
            -crate::studio::request::MAX_PITCH,
            crate::studio::request::MAX_PITCH,
        );
        let view = View {
            name: "live".to_owned(),
            orbit: Some(Orbit {
                yaw_degrees: self.yaw_degrees,
                pitch_degrees: pitch,
                distance: None,
            }),
            ortho: None,
            frame: None,
            focus: None,
            focus_joint: None,
        };
        let pose = camera::pose(&view, bounds.center(), bounds, aspect.max(0.01));
        let eye = Vec3::from_array(pose.eye);
        self.target = Vec3::from_array(pose.target);
        self.distance = (eye - self.target)
            .length()
            .clamp(*DISTANCE_RANGE.start(), *DISTANCE_RANGE.end());
        if let Lens::Orthographic { height } = &mut self.lens {
            let size = Vec3::from_array(bounds.size());
            *height = (size.y.max(size.x.max(size.z) / aspect.max(0.01)) * 1.1).max(0.01);
        }
    }

    /// Turn around the target by a drag of `dx`, `dy` pixels.
    pub(crate) fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw_degrees = (self.yaw_degrees - dx * DEGREES_PER_PIXEL).rem_euclid(360.);
        self.pitch_degrees = (self.pitch_degrees + dy * DEGREES_PER_PIXEL).clamp(-90., 90.);
    }

    /// Slide the target across the view so the subject follows a drag of
    /// `dx`, `dy` pixels in a view `height` pixels tall.
    pub(crate) fn pan(&mut self, dx: f32, dy: f32, height: f32) {
        let metres_per_pixel = match self.lens {
            Lens::Perspective { fov_y_degrees } => {
                2. * self.distance * (fov_y_degrees.to_radians() * 0.5).tan()
            }
            Lens::Orthographic { height: visible } => visible,
        } / height.max(1.);
        let up = self.up();
        let right = (self.target - self.eye()).cross(up).normalize_or_zero();
        self.target += (up * dy - right * dx) * metres_per_pixel;
    }

    /// Move toward the target by `lines` scroll lines; negative moves away.
    pub(crate) fn zoom(&mut self, lines: f32) {
        let factor = ZOOM_PER_LINE.powf(lines);
        self.distance =
            (self.distance * factor).clamp(*DISTANCE_RANGE.start(), *DISTANCE_RANGE.end());
        if let Lens::Orthographic { height } = &mut self.lens {
            *height = (*height * factor).clamp(*DISTANCE_RANGE.start(), *DISTANCE_RANGE.end());
        }
    }

    /// The unit vector from the target toward the eye.
    fn offset(&self) -> Vec3 {
        let (yaw, pitch) = (
            self.yaw_degrees.to_radians(),
            self.pitch_degrees.to_radians(),
        );
        Vec3::new(
            -yaw.sin() * pitch.cos(),
            pitch.sin(),
            -yaw.cos() * pitch.cos(),
        )
    }

    pub(crate) fn eye(&self) -> Vec3 {
        self.target + self.offset() * self.distance
    }

    /// The view's up direction: the way the eye moves as the pitch rises,
    /// which is world up at pitch 0 and still defined looking straight down.
    pub(crate) fn up(&self) -> Vec3 {
        let (yaw, pitch) = (
            self.yaw_degrees.to_radians(),
            self.pitch_degrees.to_radians(),
        );
        Vec3::new(
            yaw.sin() * pitch.sin(),
            pitch.cos(),
            yaw.cos() * pitch.sin(),
        )
    }

    /// The camera for the renderer and the activity log.
    pub(crate) fn pose(&self) -> Pose {
        let projection = match self.lens {
            Lens::Perspective { fov_y_degrees } => Projection::Perspective {
                fov_y_radians: fov_y_degrees.to_radians(),
            },
            Lens::Orthographic { height } => Projection::Orthographic { height },
        };
        Pose {
            eye: self.eye().to_array(),
            target: self.target.to_array(),
            up: self.up().to_array(),
            projection,
            near: match self.lens {
                Lens::Perspective { .. } => (self.distance * 0.001).max(0.001),
                Lens::Orthographic { .. } => 0.,
            },
            far: self.distance * 4. + 1_000.,
        }
    }

    /// The orbit that reproduces a camera an agent's render reported.
    pub(crate) fn from_agent(camera: &Camera) -> Result<Self> {
        let eye = Vec3::from_array(camera.eye);
        let target = Vec3::from_array(camera.target);
        let up = Vec3::from_array(camera.up);
        ensure!(
            eye.is_finite() && target.is_finite() && up.is_finite(),
            "The camera has values that are not finite"
        );
        let distance = (eye - target).length();
        ensure!(
            DISTANCE_RANGE.contains(&distance),
            "The camera's eye is {distance} m from its target; the Asset Studio orbits from {} to {} m",
            DISTANCE_RANGE.start(),
            DISTANCE_RANGE.end()
        );
        let offset = (eye - target) / distance;
        let pitch = offset.y.clamp(-1., 1.).asin();
        let yaw = if pitch.cos() > VERTICAL {
            (-offset.x).atan2(-offset.z)
        } else if pitch > 0. {
            // Looking straight down, the up vector points along the yaw.
            up.x.atan2(up.z)
        } else {
            (-up.x).atan2(-up.z)
        };
        let lens = match (camera.vertical_fov_degrees, camera.orthographic_height) {
            (Some(fov_y_degrees), None) => Lens::Perspective { fov_y_degrees },
            (None, Some(height)) => Lens::Orthographic { height },
            _ => anyhow::bail!(
                "The camera needs exactly one of a field of view and an orthographic height"
            ),
        };
        Ok(Self {
            target,
            yaw_degrees: yaw.to_degrees().rem_euclid(360.),
            pitch_degrees: pitch.to_degrees(),
            distance,
            lens,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: Bounds = Bounds {
        min: [-0.3, 0., -0.2],
        max: [0.3, 1.8, 0.2],
    };

    fn near(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-3
    }

    fn perspective(yaw: f32, pitch: f32) -> OrbitCamera {
        OrbitCamera {
            target: Vec3::new(0., 1., 0.),
            yaw_degrees: yaw,
            pitch_degrees: pitch,
            distance: 4.,
            lens: Lens::Perspective { fov_y_degrees: 30. },
        }
    }

    #[test]
    fn yaw_zero_looks_at_the_front_and_ninety_at_the_left() {
        let front = perspective(0., 0.);
        assert!(near(front.eye(), Vec3::new(0., 1., -4.)), "{}", front.eye());
        assert!(near(front.up(), Vec3::Y));
        let left = perspective(90., 0.);
        assert!(near(left.eye(), Vec3::new(-4., 1., 0.)), "{}", left.eye());
        // From the front, the image's right is the subject's left, −X.
        let above = perspective(0., 30.);
        let right = (-above.offset()).cross(above.up()).normalize();
        assert!(above.eye().y > 1. && near(right, Vec3::NEG_X), "{right}");
    }

    #[test]
    fn the_default_view_faces_a_gltf_front() {
        let camera = OrbitCamera::framing(&BODY, 1.);
        let toward_eye = (camera.eye() - camera.target).normalize();
        // A glTF model faces +Z, its left is +X, so the default eye is in
        // front (+Z), a little to that left (+X) and above.
        assert!(toward_eye.z > 0.7, "{toward_eye}");
        assert!(toward_eye.x > 0.3, "{toward_eye}");
        assert!(toward_eye.y > 0.1, "{toward_eye}");
        let front = perspective(GLTF_FRONT_YAW, 0.);
        assert!(near(front.eye(), Vec3::new(0., 1., 4.)), "{}", front.eye());
    }

    #[test]
    fn framing_fits_the_subject_like_a_render() {
        let camera = OrbitCamera::framing(&BODY, 1.);
        assert!(near(camera.target, Vec3::new(0., 0.9, 0.)));
        assert_eq!(
            (camera.yaw_degrees, camera.pitch_degrees),
            (DEFAULT_YAW, DEFAULT_PITCH)
        );
        // The same fit as a render's orbit view with no distance.
        let view = View {
            name: "a".into(),
            orbit: Some(Orbit {
                yaw_degrees: DEFAULT_YAW,
                pitch_degrees: DEFAULT_PITCH,
                distance: None,
            }),
            ortho: None,
            frame: None,
            focus: None,
            focus_joint: None,
        };
        let render = camera::pose(&view, BODY.center(), &BODY, 1.);
        assert!(near(camera.eye(), Vec3::from_array(render.eye)));
    }

    #[test]
    fn dragging_orbits_pans_and_zooms() {
        let mut camera = perspective(0., 0.);
        camera.orbit(-225., 500.);
        assert!((camera.yaw_degrees - 90.).abs() < 1e-3);
        assert_eq!(camera.pitch_degrees, 90., "pitch stops straight above");

        let mut camera = perspective(0., 0.);
        // The image follows the pointer, so the target moves against the
        // drag. From the front the image's right is −X, so a drag to the
        // right moves the target toward +X; a drag down moves it up.
        let height = 2. * 4. * (15f32).to_radians().tan();
        camera.pan(100., 0., 100.);
        assert!(
            near(camera.target, Vec3::new(height, 1., 0.)),
            "{}",
            camera.target
        );
        camera.pan(-100., 100., 100.);
        assert!(
            near(camera.target, Vec3::new(0., 1. + height, 0.)),
            "{}",
            camera.target
        );

        let mut camera = perspective(0., 0.);
        camera.zoom(1.);
        assert!((camera.distance - 4. * ZOOM_PER_LINE).abs() < 1e-5);
        camera.zoom(-2.);
        assert!(camera.distance > 4.);
        camera.zoom(-1000.);
        assert_eq!(camera.distance, *DISTANCE_RANGE.end());
    }

    #[test]
    fn an_agent_camera_becomes_the_same_orbit() {
        for (yaw, pitch) in [(0., 0.), (35., 12.), (200., -40.), (300., 89.)] {
            let original = perspective(yaw, pitch);
            let reported = Camera::from(original.pose());
            let rebuilt = OrbitCamera::from_agent(&reported).unwrap();
            assert!(near(rebuilt.eye(), original.eye()), "{yaw} {pitch}");
            assert!(near(rebuilt.target, original.target));
            assert!(near(rebuilt.up(), original.up()));
            let Lens::Perspective { fov_y_degrees } = rebuilt.lens else {
                panic!("a perspective camera stays perspective");
            };
            assert!((fov_y_degrees - 30.).abs() < 1e-3);
        }
        // A render's top view looks straight down with −Z up the image.
        let top = Camera {
            eye: [0., 5., 0.],
            target: [0., 0., 0.],
            up: [0., 0., -1.],
            vertical_fov_degrees: None,
            orthographic_height: Some(2.),
        };
        let rebuilt = OrbitCamera::from_agent(&top).unwrap();
        assert!(near(rebuilt.eye(), Vec3::new(0., 5., 0.)));
        assert!(near(rebuilt.up(), Vec3::NEG_Z), "{}", rebuilt.up());
        assert_eq!(rebuilt.lens, Lens::Orthographic { height: 2. });
        let mut flat = top;
        flat.eye = flat.target;
        assert!(OrbitCamera::from_agent(&flat).is_err());
    }
}

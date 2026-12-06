//! Camera placement for isolated renders, independent of the renderer.
//!
//! Steelgum subjects face −Z. Orbit yaw 0 and the `front` view look at that
//! face, and yaw 90 and `left` look at the subject's left side (−X), matching
//! `steelgum_play`'s orbit shots. Positive pitch raises the camera.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::request::{Job, Orbit, Side, View};

/// Vertical field of view for orbit views: narrow enough to keep proportions honest.
pub(crate) const FIELD_OF_VIEW_DEGREES: f32 = 30.;
/// Space left around a fitted subject.
const MARGIN: f32 = 1.08;
const NEAR: f32 = 0.005;

/// The subject's world-space bounding box.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, JsonSchema, Serialize)]
pub(crate) struct Bounds {
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

impl Bounds {
    pub(crate) fn center(&self) -> [f32; 3] {
        std::array::from_fn(|axis| (self.min[axis] + self.max[axis]) * 0.5)
    }

    pub(crate) fn size(&self) -> [f32; 3] {
        std::array::from_fn(|axis| self.max[axis] - self.min[axis])
    }

    /// Distance from a point to the box corner farthest from it.
    fn reach(&self, from: [f32; 3]) -> f32 {
        length(std::array::from_fn(|axis| {
            (self.min[axis] - from[axis])
                .abs()
                .max((self.max[axis] - from[axis]).abs())
        }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Projection {
    Perspective {
        fov_y_radians: f32,
    },
    /// Visible height in metres.
    Orthographic {
        height: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pose {
    pub(crate) eye: [f32; 3],
    pub(crate) target: [f32; 3],
    pub(crate) up: [f32; 3],
    pub(crate) projection: Projection,
    pub(crate) near: f32,
    pub(crate) far: f32,
}

impl Job {
    /// The camera for one of the job's views, once the subject's bounds are known.
    pub(crate) fn camera(&self, view: &View, bounds: &Bounds) -> Pose {
        let [width, height] = self.size;
        // A joint-focused view frames that joint's region instead of the whole subject.
        let (focus, fit) = match self.view_bounds.get(&view.name) {
            Some(region) => (region.center(), region),
            None => (
                view.focus.or(self.focus).unwrap_or_else(|| bounds.center()),
                bounds,
            ),
        };
        pose(view, focus, fit, width as f32 / height as f32)
    }
}

impl From<Pose> for crate::agent_activity::Camera {
    fn from(pose: Pose) -> Self {
        let (vertical_fov_degrees, orthographic_height) = match pose.projection {
            Projection::Perspective { fov_y_radians } => (Some(fov_y_radians.to_degrees()), None),
            Projection::Orthographic { height } => (None, Some(height)),
        };
        Self {
            eye: pose.eye,
            target: pose.target,
            up: pose.up,
            vertical_fov_degrees,
            orthographic_height,
        }
    }
}

/// Place the camera for one view. `aspect` is width over height. Renders
/// call it through [`Job::camera`]; animation strips call it per frame.
pub(crate) fn pose(view: &View, focus: [f32; 3], bounds: &Bounds, aspect: f32) -> Pose {
    let reach = bounds.reach(focus).max(0.01);
    match (view.orbit, view.ortho) {
        (Some(orbit), _) => orbit_pose(orbit, focus, reach, aspect),
        (None, Some(side)) => ortho_pose(side, view.frame, focus, bounds, reach, aspect),
        (None, None) => unreachable!("validated views have orbit or ortho"),
    }
}

fn orbit_pose(orbit: Orbit, focus: [f32; 3], reach: f32, aspect: f32) -> Pose {
    let fov_y = FIELD_OF_VIEW_DEGREES.to_radians();
    let distance = orbit.distance.unwrap_or_else(|| {
        // Fit a sphere around the focus inside the narrower of the two angles.
        let fov_x = 2. * ((fov_y * 0.5).tan() * aspect).atan();
        reach * MARGIN / (fov_y.min(fov_x) * 0.5).sin()
    });
    let (yaw, pitch) = (
        orbit.yaw_degrees.to_radians(),
        orbit.pitch_degrees.to_radians(),
    );
    let offset = [
        -yaw.sin() * pitch.cos(),
        pitch.sin(),
        -yaw.cos() * pitch.cos(),
    ];
    Pose {
        eye: add(focus, scale(offset, distance)),
        target: focus,
        up: [0., 1., 0.],
        projection: Projection::Perspective {
            fov_y_radians: fov_y,
        },
        near: NEAR,
        far: distance + reach * 2. + 1.,
    }
}

fn ortho_pose(
    side: Side,
    frame: Option<f32>,
    focus: [f32; 3],
    bounds: &Bounds,
    reach: f32,
    aspect: f32,
) -> Pose {
    // Direction from the focus to the camera, the image's up, and the world
    // axes that run across and up the image.
    let (toward, up, [across, upward]) = match side {
        Side::Front => ([0., 0., -1.], [0., 1., 0.], [0, 1]),
        Side::Back => ([0., 0., 1.], [0., 1., 0.], [0, 1]),
        Side::Left => ([-1., 0., 0.], [0., 1., 0.], [2, 1]),
        Side::Right => ([1., 0., 0.], [0., 1., 0.], [2, 1]),
        Side::Top => ([0., 1., 0.], [0., 0., -1.], [0, 2]),
        Side::Below => ([0., -1., 0.], [0., 0., -1.], [0, 2]),
    };
    let height = frame.unwrap_or_else(|| {
        // Cover the box on both sides of the focus, which may be off centre.
        let span = |axis: usize| {
            2. * (bounds.min[axis] - focus[axis])
                .abs()
                .max((bounds.max[axis] - focus[axis]).abs())
        };
        (span(upward).max(span(across) / aspect) * MARGIN).max(0.01)
    });
    let distance = reach + 1.;
    Pose {
        eye: add(focus, scale(toward, distance)),
        target: focus,
        up,
        projection: Projection::Orthographic { height },
        near: 0.,
        far: distance + reach + 1.,
    }
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|axis| a[axis] + b[axis])
}

fn scale(a: [f32; 3], factor: f32) -> [f32; 3] {
    a.map(|value| value * factor)
}

fn length(a: [f32; 3]) -> f32 {
    a.iter().map(|value| value * value).sum::<f32>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: Bounds = Bounds {
        min: [-0.5, 0., -0.5],
        max: [0.5, 2., 0.5],
    };

    fn orbit(yaw: f32, pitch: f32, distance: Option<f32>) -> View {
        View {
            name: "view".to_owned(),
            orbit: Some(Orbit {
                yaw_degrees: yaw,
                pitch_degrees: pitch,
                distance,
            }),
            ortho: None,
            frame: None,
            focus: None,
            focus_joint: None,
        }
    }

    fn ortho(side: Side, frame: Option<f32>) -> View {
        View {
            name: "view".to_owned(),
            orbit: None,
            ortho: Some(side),
            frame,
            focus: None,
            focus_joint: None,
        }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn orbit_yaw_matches_the_play_tool_convention() {
        let focus = [1., 1., 1.];
        let front = pose(&orbit(0., 0., Some(2.)), focus, &UNIT, 1.);
        assert!(close(front.eye, [1., 1., -1.]), "{:?}", front.eye);
        let left = pose(&orbit(90., 0., Some(2.)), focus, &UNIT, 1.);
        assert!(close(left.eye, [-1., 1., 1.]), "{:?}", left.eye);
        let above = pose(&orbit(0., 90., Some(2.)), focus, &UNIT, 1.);
        assert!(close(above.eye, [1., 3., 1.]), "{:?}", above.eye);
        assert_eq!(front.target, focus);
    }

    #[test]
    fn a_fitted_orbit_keeps_the_whole_box_in_view() {
        let center = UNIT.center();
        for aspect in [0.5, 1., 2.] {
            let fitted = pose(&orbit(30., 20., None), center, &UNIT, aspect);
            let distance = length(std::array::from_fn(|axis| fitted.eye[axis] - center[axis]));
            let fov_y = FIELD_OF_VIEW_DEGREES.to_radians();
            let fov_x = 2. * ((fov_y * 0.5).tan() * aspect).atan();
            let visible = distance * (fov_y.min(fov_x) * 0.5).sin();
            assert!(visible >= UNIT.reach(center), "aspect {aspect}");
            assert!(fitted.far > distance + UNIT.reach(center));
        }
    }

    #[test]
    fn ortho_views_look_along_their_axis_and_fit_the_box() {
        let center = UNIT.center();
        let front = pose(&ortho(Side::Front, None), center, &UNIT, 1.);
        assert!(front.eye[2] < center[2] && close([front.eye[0], front.eye[1], 0.], [0., 1., 0.]));
        // The box is 2 m tall, so the fitted frame is a little more than that.
        let Projection::Orthographic { height } = front.projection else {
            panic!("an ortho view")
        };
        assert!((2.0..2.3).contains(&height), "{height}");

        let left = pose(&ortho(Side::Left, Some(0.5)), center, &UNIT, 1.);
        assert!(left.eye[0] < center[0]);
        assert_eq!(left.projection, Projection::Orthographic { height: 0.5 });

        let top = pose(&ortho(Side::Top, None), center, &UNIT, 1.);
        assert!(top.eye[1] > UNIT.max[1]);
        assert_eq!(top.up, [0., 0., -1.]);
        // Seen from above, the box is 1 m square.
        let Projection::Orthographic { height } = top.projection else {
            panic!("an ortho view")
        };
        assert!((1.0..1.2).contains(&height), "{height}");
    }

    #[test]
    fn reports_world_space_poses_for_the_activity_log() {
        let center = UNIT.center();
        let orbit =
            crate::agent_activity::Camera::from(pose(&orbit(0., 0., Some(2.)), center, &UNIT, 1.));
        assert_eq!(orbit.target, center);
        assert!(close(orbit.eye, [0., 1., -2.]), "{:?}", orbit.eye);
        assert!((orbit.vertical_fov_degrees.unwrap() - FIELD_OF_VIEW_DEGREES).abs() < 1e-4);
        assert_eq!(orbit.orthographic_height, None);
        let top = crate::agent_activity::Camera::from(pose(
            &ortho(Side::Top, Some(3.)),
            center,
            &UNIT,
            1.,
        ));
        assert_eq!(
            (top.vertical_fov_degrees, top.orthographic_height),
            (None, Some(3.))
        );
        assert_eq!(top.up, [0., 0., -1.]);
    }

    #[test]
    fn a_joint_focused_view_aims_at_its_region() {
        let hand = Bounds {
            min: [0.3, 1.2, -0.1],
            max: [0.5, 1.4, 0.1],
        };
        let job = Job {
            kind: <Job as steelgum::kinds::EngineKind>::ID.as_str().to_owned(),
            version: <Job as steelgum::kinds::EngineKind>::VERSION,
            root: "game".into(),
            directory: "captures".into(),
            pieces: Vec::new(),
            materials: None,
            views: Vec::new(),
            focus: Some([0., 0., 0.]),
            size: [768, 768],
            background: [0, 0, 0],
            show_bounds: false,
            view_bounds: [("view".to_owned(), hand)].into(),
        };
        let joint = job.camera(&orbit(0., 0., None), &UNIT);
        assert_eq!(joint.target, hand.center());
        let mut other = orbit(0., 0., None);
        other.name = "whole".to_owned();
        assert_eq!(job.camera(&other, &UNIT).target, [0., 0., 0.]);
        assert!(close(joint.eye, [0.4, 1.3, joint.eye[2]]) && joint.eye[2] < 0.);
    }

    #[test]
    fn an_off_centre_focus_still_frames_the_box() {
        let focus = [0., 0.5, 0.];
        let front = pose(&ortho(Side::Front, None), focus, &UNIT, 2.);
        let Projection::Orthographic { height } = front.projection else {
            panic!("an ortho view")
        };
        // 1.5 m above the focus, so 3 m covers both sides.
        assert!((3.0..3.3).contains(&height), "{height}");
        assert!(front.far - front.near > 2. * UNIT.reach(focus));
    }

    /// A joint-focused view passes the joint's region as the bounds to fit.
    #[test]
    fn a_joint_region_is_framed_close_up() {
        let hand = Bounds {
            min: [-0.25, 1.3, 0.25],
            max: [-0.15, 1.42, 0.37],
        };
        let center = hand.center();
        let fitted = pose(&orbit(120., 20., None), center, &hand, 1.);
        let distance = length(std::array::from_fn(|axis| fitted.eye[axis] - center[axis]));
        // A 12 cm box fills the frame from well under a metre away.
        assert!((0.2..0.5).contains(&distance), "{distance}");
        assert_eq!(fitted.target, center);
        let set = pose(&orbit(120., 20., Some(0.6)), center, &hand, 1.);
        let distance = length(std::array::from_fn(|axis| set.eye[axis] - center[axis]));
        assert!((distance - 0.6).abs() < 1e-5);
    }
}

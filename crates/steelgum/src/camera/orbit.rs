//! Orbit cameras: circling a centre and looking at it, from the rig's own
//! yaw, pitch and distance or those a run-time request asks for, framed
//! off to one side and pulled in front of what blocks cameras.

use glam::{Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::rig::{Orbit, OrbitCenter, OrbitPullIn};
use super::solve::{CollisionProbe, SubjectPose, view_rotation, yaw_pitch};

/// The yaw, pitch and distance an orbit rig shows instead of its own, as
/// a game asks with an orbit request, such as a drag round a character.
/// They mean what the rig's own fields mean.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OrbitView {
    pub yaw_degrees: f32,
    /// Kept within the rig's pitch limits.
    pub pitch_degrees: f32,
    /// Kept within the rig's distance limits.
    pub distance: f32,
    /// Moves the rig's centre right, up and back in the subject's facing
    /// frame (turned by its look's yaw), in metres, such as a capture shot
    /// framing a point above the feet.
    pub center_offset: [f32; 3],
}

impl OrbitView {
    /// Whether every value is a finite number, as a request must be.
    pub fn is_finite(&self) -> bool {
        [self.yaw_degrees, self.pitch_degrees, self.distance]
            .iter()
            .chain(&self.center_offset)
            .all(|value| value.is_finite())
    }
}

/// An orbit camera: circling its centre at the rig's yaw, pitch and
/// distance, or those `asked`, looking at the centre framed by the rig's
/// `framing_offset` and pulled in by its `pull_in`.
pub fn orbit(
    rig: &Orbit,
    subject: &SubjectPose,
    view: Quat,
    asked: Option<&OrbitView>,
    probe: &dyn CollisionProbe,
) -> (Vec3, Quat) {
    let center = center(&rig.center, subject, view)
        + asked.map_or(Vec3::ZERO, |asked| facing(view, asked.center_offset));
    let (mut yaw, mut pitch, distance) = match asked {
        Some(asked) => {
            let [nearest, farthest] = rig.distance_limits_metres;
            let distance = asked.distance.clamp(nearest, farthest);
            (asked.yaw_degrees, asked.pitch_degrees, distance)
        }
        None => (rig.yaw_degrees, rig.pitch_degrees, rig.distance),
    };
    if rig.follows_view {
        let [view_yaw, view_pitch] = yaw_pitch(view);
        yaw += view_yaw;
        // Looking up lowers the camera, as if it hung behind the head.
        pitch -= view_pitch;
    }
    let [low, high] = rig.pitch_limits_degrees;
    let rotation = view_rotation(yaw, -pitch.clamp(low, high));
    // Back from the centre and to the side, so the camera looks past the
    // centre with it framed off to one side.
    let reach = rotation * Vec3::new(rig.framing_offset, 0., 1.) * distance;
    let share = match rig.pull_in {
        OrbitPullIn::None => 1.,
        OrbitPullIn::Sphere { radius } => probe.clear_fraction(center, center + reach, radius),
    };
    (center + reach * share, rotation)
}

/// The point an orbit circles this frame.
fn center(center: &OrbitCenter, subject: &SubjectPose, view: Quat) -> Vec3 {
    match center {
        OrbitCenter::Subject { height } => subject.origin + Vec3::Y * *height,
        OrbitCenter::Point { position } => Vec3::from_array(*position),
        OrbitCenter::Facing { offset } => subject.origin + facing(view, *offset),
        // The runner resolved the eye point onto the subject's pose.
        OrbitCenter::Eye { .. } => subject.eye,
    }
}

/// `offset` right, up and back in the frame of the look's yaw alone.
fn facing(view: Quat, offset: [f32; 3]) -> Vec3 {
    let [yaw, _] = yaw_pitch(view);
    view_rotation(yaw, 0.) * Vec3::from_array(offset)
}

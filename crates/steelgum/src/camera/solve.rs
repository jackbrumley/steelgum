//! Placing a camera from its rig and its subject's pose. Pure functions of
//! their inputs: the same subject, rig, probe and time step give the same
//! camera on every machine.
//!
//! Angles follow capture shots: yaw 0 looks towards -Z and 90 towards -X,
//! and pitch is up positive. A camera looks along its local -Z with +Y up,
//! as in Bevy.

use glam::{Mat3, Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::rig::{EyePoint, FirstPerson, FovMode, Orbit, OrbitCenter, Shoulder};

/// Where the camera's subject is: its origin and its eye, both in world
/// space. A client builds it from the predicted or interpolated subject,
/// so it is plain data that crosses a network as is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubjectPose {
    /// The subject's origin in world space, in metres.
    pub origin: Vec3,
    /// The subject's eye in world space, from [`resolve_eye`].
    pub eye: Vec3,
}

/// Everything besides the subject's pose that places the camera: the rig,
/// where the subject looks and the view mode. With the subject's pose it
/// fixes the camera, so a client can solve from replicated or predicted
/// values; the runner publishes the parts gameplay reads (the rig and the
/// mode) as declared state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraInput {
    /// The ID of the rig to view through.
    pub rig: String,
    /// Where the subject looks: yaw and pitch in degrees, as
    /// [`view_rotation`] takes them.
    pub look_degrees: [f32; 2],
    /// Default, aim or zoom.
    pub mode: FovMode,
}

impl CameraInput {
    /// The rotation the subject looks along.
    pub fn view(&self) -> Quat {
        let [yaw, pitch] = self.look_degrees;
        view_rotation(yaw, pitch)
    }
}

/// A solved camera for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraPose {
    pub position: Vec3,
    pub rotation: Quat,
    /// The vertical field of view, in degrees.
    pub fov_degrees: f32,
    /// The near clipping plane, in metres.
    pub near_clip: f32,
}

/// What a camera may not pass through.
pub trait CollisionProbe {
    /// How far a sphere of `radius` gets from `from` towards `to` before it
    /// touches a surface, as a share of the way from 0 to 1. A sphere that
    /// starts inside a surface ignores it, so a subject's own body does not
    /// stop its camera.
    fn clear_fraction(&self, from: Vec3, to: Vec3, radius: f32) -> f32;
}

/// Nothing stops the camera: for scenes with no solid geometry and tests.
#[derive(Clone, Copy, Debug)]
pub struct NoCollision;

impl CollisionProbe for NoCollision {
    fn clear_fraction(&self, _from: Vec3, _to: Vec3, _radius: f32) -> f32 {
        1.
    }
}

/// The rotation that looks along `yaw_degrees` and `pitch_degrees`.
pub fn view_rotation(yaw_degrees: f32, pitch_degrees: f32) -> Quat {
    Quat::from_rotation_y(yaw_degrees.to_radians())
        * Quat::from_rotation_x(pitch_degrees.to_radians())
}

/// The yaw and pitch, in degrees, that a rotation looks along.
pub fn yaw_pitch(rotation: Quat) -> [f32; 2] {
    let forward = rotation * Vec3::NEG_Z;
    let yaw = (-forward.x).atan2(-forward.z);
    let pitch = forward.y.clamp(-1., 1.).asin();
    [yaw.to_degrees(), pitch.to_degrees()]
}

/// A rotation that looks along `forward` with `up` as near straight up as
/// it can be. A forward along `up` falls back to the world's -Z as up, so
/// a camera looking straight down still has a frame.
pub fn look_rotation(forward: Vec3, up: Vec3) -> Quat {
    let Some(forward) = forward.try_normalize() else {
        return Quat::IDENTITY;
    };
    let right = forward
        .cross(up)
        .try_normalize()
        .or_else(|| forward.cross(Vec3::NEG_Z).try_normalize())
        .unwrap_or(Vec3::X);
    let up = right.cross(forward);
    Quat::from_mat3(&Mat3::from_cols(right, up, -forward)).normalize()
}

/// The subject's eye: its origin raised by `eye_height`, or the named
/// joint's world position from `joint`.
pub fn resolve_eye(
    eye: &EyePoint,
    origin: Vec3,
    eye_height: f32,
    joint: impl Fn(&str) -> Option<Vec3>,
) -> Result<Vec3, String> {
    match eye {
        EyePoint::Subject => Ok(origin + Vec3::Y * eye_height),
        EyePoint::Joint { joint: name } => {
            joint(name).ok_or_else(|| format!("the subject has no joint named {name:?}"))
        }
    }
}

/// A first-person camera: at the eye plus its offset, looking with the subject.
pub fn first_person(rig: &FirstPerson, subject: &SubjectPose, view: Quat) -> (Vec3, Quat) {
    let position = subject.eye + view * Vec3::from_array(rig.offset);
    (position, view)
}

/// An orbit camera: circling its centre, looking at it.
pub fn orbit(rig: &Orbit, subject: &SubjectPose, view: Quat) -> (Vec3, Quat) {
    let center = match &rig.center {
        OrbitCenter::Subject { height } => subject.origin + Vec3::Y * *height,
        OrbitCenter::Point { position } => Vec3::from_array(*position),
    };
    let [mut yaw, mut pitch] = [rig.yaw_degrees, rig.pitch_degrees];
    if rig.follows_view {
        let [view_yaw, view_pitch] = yaw_pitch(view);
        yaw += view_yaw;
        // Looking up lowers the camera, as if it hung behind the head.
        pitch -= view_pitch;
    }
    let [low, high] = rig.pitch_limits_degrees;
    let rotation = view_rotation(yaw, -pitch.clamp(low, high));
    let position = center - rotation * Vec3::NEG_Z * rig.distance;
    (position, rotation)
}

/// The state a shoulder camera carries from frame to frame: how far from
/// the eye it was, so it eases back out after a wall pulled it in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoulderState {
    pub distance: f32,
}

/// A shoulder camera for an aim blend from 0 at the default offset to 1 at
/// the aim offset. A surface between the eye and the camera pulls it in at
/// once; once clear it eases back out from `previous`. It turns so its
/// centre ray meets the subject's aim where the aim first meets a surface.
pub fn shoulder(
    rig: &Shoulder,
    subject: &SubjectPose,
    view: Quat,
    aim: f32,
    previous: Option<ShoulderState>,
    probe: &dyn CollisionProbe,
    seconds: f32,
) -> (Vec3, Quat, ShoulderState) {
    let [yaw, pitch] = yaw_pitch(view);
    let [low, high] = rig.pitch_limits_degrees;
    let frame = view_rotation(yaw, pitch.clamp(low, high));
    let offset = Vec3::from_array(rig.offset).lerp(Vec3::from_array(rig.aim_offset), aim);
    let wanted = frame * offset;
    let length = wanted.length();
    let allowed = if length > f32::EPSILON {
        probe
            .clear_fraction(subject.eye, subject.eye + wanted, rig.probe_radius)
            .clamp(0., 1.)
            * length
    } else {
        0.
    };
    let distance = match previous {
        Some(previous) if allowed > previous.distance && rig.ease_out_seconds > 0. => {
            let share = 1. - (-seconds.max(0.) / rig.ease_out_seconds).exp();
            previous.distance + (allowed - previous.distance) * share
        }
        _ => allowed,
    };
    let position = subject.eye + wanted.normalize_or_zero() * distance;
    let aim_direction = view * Vec3::NEG_Z;
    let [nearest, reach] = rig.converge_metres;
    let hit = probe.clear_fraction(subject.eye, subject.eye + aim_direction * reach, 0.);
    let focus = (hit.clamp(0., 1.) * reach).max(nearest);
    let target = subject.eye + aim_direction * focus;
    let rotation = look_rotation(target - position, view * Vec3::Y);
    (position, rotation, ShoulderState { distance })
}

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

use super::mount::{EyeAnchors, mount_view};
use super::rig::{EyePoint, EyeSource, FirstPerson, FovMode, MissingJoint, Orbit, OrbitCenter};

/// Where the camera's subject is: its origin and its eye, both in world
/// space. A client builds it from the predicted or interpolated subject,
/// so it is plain data that crosses a network as is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubjectPose {
    /// The subject's origin in world space, in metres.
    pub origin: Vec3,
    /// The subject's eye in world space, from [`resolve_eye`].
    pub eye: Vec3,
    /// The rotation of the mount the eye rides on, which a mount eye's
    /// look turns with; identity for an eye on the subject.
    pub mount_rotation: Quat,
}

impl SubjectPose {
    /// A subject at `origin` with its eye at `eye`, on no mount.
    pub fn standing(origin: Vec3, eye: Vec3) -> Self {
        Self {
            origin,
            eye,
            mount_rotation: Quat::IDENTITY,
        }
    }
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
    /// Whether the camera is inside the subject's body: a shoulder camera
    /// pulled closer to the eye than its rig's `hide_subject_metres`. A
    /// runner then hides the subject's body and regions from it.
    pub inside_subject: bool,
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

/// The subject's pose with its eye resolved, and where the eye came
/// from: its origin raised by `eye_height`, the named joint from
/// `anchors`, or the point on a scene object. A missing joint is an error,
/// or the raised origin when the eye says so; a missing object is an
/// error.
pub fn resolve_eye(
    eye: &EyePoint,
    origin: Vec3,
    eye_height: f32,
    anchors: &dyn EyeAnchors,
) -> Result<(SubjectPose, EyeSource), String> {
    let raised = origin + Vec3::Y * eye_height;
    let standing = |eye, source| Ok((SubjectPose::standing(origin, eye), source));
    match eye {
        EyePoint::Subject => standing(raised, EyeSource::Subject),
        EyePoint::Joint {
            joint: name,
            when_missing,
        } => match (anchors.joint(name), when_missing) {
            (Some(position), _) => standing(position, EyeSource::Joint),
            (None, MissingJoint::SubjectEye) => standing(raised, EyeSource::MissingJoint),
            (None, MissingJoint::Error) => Err(format!("the subject has no joint named {name:?}")),
        },
        EyePoint::Mount { object, offset, .. } => {
            let mount = anchors
                .mount(object)
                .ok_or_else(|| format!("the scene has no object {object:?} to mount the eye on"))?;
            let pose = SubjectPose {
                origin,
                eye: mount.eye(*offset),
                mount_rotation: mount.rotation,
            };
            Ok((pose, EyeSource::Mount))
        }
    }
}

/// A first-person camera: at the eye plus its offset, looking with the subject.
/// A mount eye looks as its `look` says, turned with the mount.
pub fn first_person(rig: &FirstPerson, subject: &SubjectPose, view: Quat) -> (Vec3, Quat) {
    let view = match &rig.eye {
        EyePoint::Mount { look, .. } => mount_view(*look, subject.mount_rotation, view),
        EyePoint::Subject | EyePoint::Joint { .. } => view,
    };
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

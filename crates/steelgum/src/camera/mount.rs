//! Mount eyes: a first-person camera carried by a scene object, such as a
//! vehicle, instead of by the subject. The eye follows the object's pose
//! as the scene logic reports it, so the game moves nothing for the camera.

use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::rig::MountLook;

/// Where a mount is this frame and how it is turned.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MountPose {
    /// The object's centre in world space, in metres.
    pub position: Vec3,
    /// The object's rotation.
    pub rotation: Quat,
}

impl MountPose {
    /// The pose of a scene object at `center`, turned by a scene rotation
    /// in degrees (`[pitch, yaw, roll]`, applied yaw, pitch, then roll; see
    /// [`crate::scene_rotation`]), or on the world axes for `None`.
    pub fn of_scene_object(center: [f32; 3], rotation: Option<[f32; 3]>) -> Self {
        let rotation = rotation.map_or(Quat::IDENTITY, |degrees| {
            let [pitch, yaw, roll] = degrees.map(f32::to_radians);
            Quat::from_euler(EulerRot::YXZ, yaw, pitch, roll)
        });
        Self {
            position: Vec3::from_array(center),
            rotation,
        }
    }

    /// The eye `offset` away along the object's own axes.
    pub fn eye(&self, offset: [f32; 3]) -> Vec3 {
        self.position + self.rotation * Vec3::from_array(offset)
    }
}

/// What an eye may sit on besides the subject's origin: its joints by
/// name, the points it supplies by name and scene objects by ID. Runners
/// answer from their skeleton, their subject and their scene.
pub trait EyeAnchors {
    /// The world position of the subject's joint `name`.
    fn joint(&self, name: &str) -> Option<Vec3>;
    /// The world position of the point `name` the subject supplies now.
    fn point(&self, name: &str) -> Option<Vec3>;
    /// The pose of the scene object `object`.
    fn mount(&self, object: &str) -> Option<MountPose>;
}

/// [`EyeAnchors`] from three lookups.
pub struct Anchors<Joint, Point, Mount>
where
    Joint: Fn(&str) -> Option<Vec3>,
    Point: Fn(&str) -> Option<Vec3>,
    Mount: Fn(&str) -> Option<MountPose>,
{
    pub joint: Joint,
    pub point: Point,
    pub mount: Mount,
}

impl<Joint, Point, Mount> EyeAnchors for Anchors<Joint, Point, Mount>
where
    Joint: Fn(&str) -> Option<Vec3>,
    Point: Fn(&str) -> Option<Vec3>,
    Mount: Fn(&str) -> Option<MountPose>,
{
    fn joint(&self, name: &str) -> Option<Vec3> {
        (self.joint)(name)
    }

    fn point(&self, name: &str) -> Option<Vec3> {
        (self.point)(name)
    }

    fn mount(&self, object: &str) -> Option<MountPose> {
        (self.mount)(object)
    }
}

/// The rotation a mount eye looks along, from the subject's `view` and
/// the mount's `rotation`.
pub fn mount_view(look: MountLook, rotation: Quat, view: Quat) -> Quat {
    match look {
        MountLook::Subject => view,
        MountLook::Mount => rotation,
        MountLook::MountAndSubject => rotation * view,
    }
}

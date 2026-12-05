//! Placing the rig camera each frame from the subject, the camera input
//! and what blocks the camera.

use bevy::prelude::*;
use steelgum::camera::{
    Anchors, BoxProbe, CollisionProbe, EyeSource, MountPose, NoCollision, SubjectPose,
    subject_pose, yaw_pitch,
};
use steelgum_platform::error_chain::ErrorChain;

use super::{
    ActiveCamera, CameraCollision, CameraSubject, JointSearch, Reported, RigCamera, SubjectLook,
};
use crate::runner::logic::SceneLogic;

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system takes each query and resource it reads as a parameter"
)]
pub(super) fn solve(
    time: Res<Time>,
    mut active: ResMut<ActiveCamera>,
    collision: Option<Res<CameraCollision>>,
    logic: Option<Res<SceneLogic>>,
    subjects: Query<(Entity, &Transform, &CameraSubject), Without<RigCamera>>,
    joints: Query<(&Name, &GlobalTransform)>,
    children: Query<&Children>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<RigCamera>>,
    mut reported: Local<Reported>,
) {
    let rig = match active.active_rig() {
        Ok(rig) => rig.clone(),
        Err(error) => {
            reported.once(ErrorChain(&error).to_string());
            return;
        }
    };
    let (subject, eye) = if rig.needs_subject() {
        let Ok((entity, transform, subject)) = subjects.single() else {
            reported.once(format!(
                "camera rig {:?} follows the entity marked CameraSubject, and there are {} of them; the game must keep exactly one",
                active.rig(),
                subjects.iter().count()
            ));
            return;
        };
        let root = match subject.joints {
            JointSearch::Subject => entity,
            JointSearch::Under(body) => body,
        };
        let anchors = Anchors {
            joint: |name: &str| {
                children
                    .iter_descendants(root)
                    .filter_map(|child| joints.get(child).ok())
                    .find(|(joint, _)| joint.as_str() == name)
                    .map(|(_, global)| global.translation())
            },
            point: |name: &str| subject.points.get(name).copied(),
            // A mount eye rides a scene object where the scene logic has it.
            mount: |object: &str| {
                let logic = logic.as_ref()?;
                let object = logic.scene().object(object)?;
                let pose = logic.pose(object);
                Some(MountPose::of_scene_object(pose.center, pose.rotation))
            },
        };
        active.input.look_degrees = match subject.look {
            SubjectLook::Facing => yaw_pitch(transform.rotation),
            SubjectLook::Degrees(look) => look,
        };
        match subject_pose(&rig, transform.translation, subject.eye_height, &anchors) {
            Ok(pose) => pose,
            Err(message) => {
                reported.once(format!("camera rig {:?}: {message}", active.rig()));
                return;
            }
        }
    } else {
        // An orbit round a fixed point reads nothing from a subject.
        let nowhere = SubjectPose::standing(Vec3::ZERO, Vec3::ZERO);
        (nowhere, EyeSource::Subject)
    };
    let scene_solids;
    let probe: &dyn CollisionProbe = match (&collision, &logic) {
        (Some(collision), _) => collision.0.as_ref(),
        (None, Some(logic)) => {
            scene_solids = BoxProbe::camera_blockers(logic.scene(), logic.logic());
            &scene_solids
        }
        // No scene and no game geometry: nothing to collide with.
        (None, None) => &NoCollision,
    };
    let input = active.input.clone();
    let pose = match active
        .runtime
        .solve(&subject, &input, probe, time.delta_secs())
    {
        Ok(pose) => pose,
        Err(error) => {
            reported.once(ErrorChain(&error).to_string());
            return;
        }
    };
    for (mut transform, mut projection) in &mut cameras {
        *transform = Transform::from_translation(pose.position).with_rotation(pose.rotation);
        if let Projection::Perspective(perspective) = &mut *projection {
            perspective.fov = pose.fov_degrees.to_radians();
            perspective.near = pose.near_clip;
        }
    }
    active.pose = Some(pose);
    active.eye = eye;
}

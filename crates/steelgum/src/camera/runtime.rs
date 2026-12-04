//! A running camera: the active rig, its view mode, the field of view and
//! aim blends in progress, and the state a shoulder camera carries between
//! frames. Runners keep one and solve it once a frame.

use glam::Vec3;

use super::CameraProfile;
use super::blend::Blend;
use super::rig::{EyePoint, FovMode, OrbitCenter, Rig, RigView};
use super::solve::{
    CameraPose, CollisionProbe, ShoulderState, SubjectPose, first_person, orbit, shoulder,
};

/// A rig ID the profile does not have.
#[derive(Clone, Debug, PartialEq, thiserror::Error)]
#[error("there is no camera rig {rig:?}; the camera profile has {known}")]
pub struct UnknownRig {
    pub rig: String,
    pub known: String,
}

/// See the module documentation.
#[derive(Clone, Debug, PartialEq)]
pub struct CameraRuntime {
    profile: CameraProfile,
    rig: usize,
    mode: FovMode,
    fov: Blend,
    /// From 0 at a shoulder rig's offset to 1 at its aim offset.
    aim: Blend,
    shoulder: Option<ShoulderState>,
}

impl CameraRuntime {
    /// Start on the profile's default rig in the default view mode.
    pub fn new(profile: CameraProfile) -> Result<Self, UnknownRig> {
        let rig = profile.rig_index(&profile.default_rig)?;
        let fov = Blend::settled(profile.rigs[rig].fov.default_degrees);
        Ok(Self {
            profile,
            rig,
            mode: FovMode::Default,
            fov,
            aim: Blend::settled(0.),
            shoulder: None,
        })
    }

    pub fn profile(&self) -> &CameraProfile {
        &self.profile
    }

    pub fn rig(&self) -> &Rig {
        &self.profile.rigs[self.rig]
    }

    pub fn mode(&self) -> FovMode {
        self.mode
    }

    /// Switch to another rig. Its field of view blends in from the one in
    /// view, over the new rig's blend time; a shoulder camera starts afresh.
    pub fn select_rig(&mut self, id: &str) -> Result<(), UnknownRig> {
        let rig = self.profile.rig_index(id)?;
        if rig == self.rig {
            return Ok(());
        }
        self.rig = rig;
        self.shoulder = None;
        self.aim_towards_mode();
        let fov = self.rig().fov;
        self.fov.head_for(fov.degrees(self.mode), fov.blend_seconds);
        Ok(())
    }

    /// Switch view mode, blending the field of view and a shoulder camera's offset.
    pub fn select_mode(&mut self, mode: FovMode) {
        if mode == self.mode {
            return;
        }
        self.mode = mode;
        let fov = self.rig().fov;
        self.fov.head_for(fov.degrees(mode), fov.blend_seconds);
        self.aim_towards_mode();
    }

    /// Finish every blend and forget the shoulder camera's easing, so the
    /// next frame shows the settled view, as a capture shot starts.
    pub fn settle(&mut self) {
        self.fov.finish();
        self.aim.finish();
        self.shoulder = None;
    }

    /// Replace the profile, as live reload does, keeping the active rig
    /// and mode when the new profile still has the rig. Otherwise the new
    /// default rig takes over.
    pub fn replace_profile(&mut self, profile: CameraProfile) -> Result<(), UnknownRig> {
        let id = self.rig().id.clone();
        let mode = self.mode;
        let mut fresh = Self::new(profile)?;
        if fresh.profile.rig_index(&id).is_ok() {
            fresh.select_rig(&id)?;
        }
        fresh.select_mode(mode);
        fresh.settle();
        *self = fresh;
        Ok(())
    }

    /// The eye the active rig needs, so the runner can find a joint first.
    pub fn eye_point(&self) -> &EyePoint {
        match &self.rig().view {
            RigView::FirstPerson(rig) => &rig.eye,
            RigView::Shoulder(_) | RigView::Orbit(_) => &EyePoint::Subject,
        }
    }

    /// Whether the active rig places its camera from the subject. An orbit
    /// round a fixed point that does not follow the view needs no subject.
    pub fn needs_subject(&self) -> bool {
        match &self.rig().view {
            RigView::Orbit(view) => {
                view.follows_view || matches!(view.center, OrbitCenter::Subject { .. })
            }
            RigView::FirstPerson(_) | RigView::Shoulder(_) => true,
        }
    }

    /// Advance the blends by `seconds` and place the camera.
    pub fn solve(
        &mut self,
        subject: &SubjectPose,
        probe: &dyn CollisionProbe,
        seconds: f32,
    ) -> CameraPose {
        let fov_degrees = self.fov.advance(seconds);
        let aim = self.aim.advance(seconds);
        let rig = &self.profile.rigs[self.rig];
        let (position, rotation) = match &rig.view {
            RigView::FirstPerson(view) => first_person(view, subject),
            RigView::Orbit(view) => orbit(view, subject),
            RigView::Shoulder(view) => {
                let (position, rotation, state) =
                    shoulder(view, subject, aim, self.shoulder, probe, seconds);
                self.shoulder = Some(state);
                (position, rotation)
            }
        };
        CameraPose {
            position,
            rotation,
            fov_degrees,
            near_clip: rig.near_clip,
        }
    }

    fn aim_towards_mode(&mut self) {
        let seconds = match &self.rig().view {
            RigView::Shoulder(rig) => rig.aim_blend_seconds,
            RigView::FirstPerson(_) | RigView::Orbit(_) => 0.,
        };
        let target = if self.mode.aiming() { 1. } else { 0. };
        self.aim.head_for(target, seconds);
    }
}

/// A subject's pose at `origin`, looking along `view`, with its eye
/// resolved for the active rig of `runtime`. `joint` finds a joint's world
/// position by name for a rig attached to one.
pub fn subject_pose(
    runtime: &CameraRuntime,
    origin: Vec3,
    view: glam::Quat,
    eye_height: f32,
    joint: impl Fn(&str) -> Option<Vec3>,
) -> Result<SubjectPose, String> {
    let eye = super::solve::resolve_eye(runtime.eye_point(), origin, eye_height, joint)?;
    Ok(SubjectPose { origin, view, eye })
}

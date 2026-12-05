//! A running camera: the field of view and aim blends in progress and the
//! state a shoulder camera carries between frames. The rig and view mode
//! come in with each frame's [`CameraInput`], so the camera holds nothing
//! gameplay reads: it only smooths towards what the input asks for. Runners
//! keep one and solve it once a frame.

use glam::Vec3;

use super::CameraProfile;
use super::blend::Blend;
use super::mount::EyeAnchors;
use super::orbit::orbit;
use super::rig::{
    EyePoint, EyeSource, FovMode, Orbit, OrbitCenter, Rig, RigView, ShoulderFallback,
};
use super::shoulder::{ShoulderPlace, ShoulderState, shoulder};
use super::solve::{
    CameraInput, CameraPose, CollisionProbe, SubjectPose, first_person, resolve_eye,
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
    /// The rig and mode of the last solved frame, which blends start from.
    rig: usize,
    mode: FovMode,
    fov: Blend,
    /// From 0 at a shoulder rig's offset to 1 at its aim offset.
    aim: Blend,
    shoulder: Option<ShoulderState>,
}

impl CameraRuntime {
    /// Start settled on the profile's default rig in the default view mode.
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

    /// The ID of the fallback spot a shoulder rig is on or heading for:
    /// `None` on its own offset, on another kind of rig and before the
    /// first frame.
    pub fn shoulder_spot(&self) -> Option<&str> {
        let ShoulderPlace::Spot(index) = self.shoulder?.place else {
            return None;
        };
        match &self.profile.rigs[self.rig].view {
            RigView::Shoulder(rig) => match &rig.fallback {
                ShoulderFallback::Spots(spots) => {
                    spots.spots.get(index).map(|spot| spot.id.as_str())
                }
                ShoulderFallback::PullIn => None,
            },
            RigView::FirstPerson(_) | RigView::Orbit(_) => None,
        }
    }

    /// The input of a camera that has not been told anything: the default
    /// rig, looking along -Z, in the default mode.
    pub fn default_input(&self) -> CameraInput {
        CameraInput {
            rig: self.profile.default_rig.clone(),
            look_degrees: [0., 0.],
            mode: FovMode::Default,
            orbit: None,
        }
    }

    /// Finish every blend and forget the shoulder camera's easing, so the
    /// next frame shows the settled view of its input, as a capture shot
    /// starts.
    pub fn settle(&mut self) {
        self.fov.finish();
        self.aim.finish();
        self.shoulder = None;
    }

    /// Replace the profile, as live reload does. The camera starts afresh
    /// on the new profile's default rig and blends to the next input.
    pub fn replace_profile(&mut self, profile: CameraProfile) -> Result<(), UnknownRig> {
        *self = Self::new(profile)?;
        Ok(())
    }

    /// Advance the blends by `seconds` towards `input` and place the
    /// camera for the subject at `subject`. A change of rig blends the
    /// field of view in from the one in view and starts a shoulder camera
    /// afresh; a change of mode blends the field of view and the shoulder
    /// offset.
    pub fn solve(
        &mut self,
        subject: &SubjectPose,
        input: &CameraInput,
        probe: &dyn CollisionProbe,
        seconds: f32,
    ) -> Result<CameraPose, UnknownRig> {
        let rig = self.profile.rig_index(&input.rig)?;
        if rig != self.rig || input.mode != self.mode {
            if rig != self.rig {
                self.shoulder = None;
            }
            self.rig = rig;
            self.mode = input.mode;
            let fov = self.profile.rigs[rig].fov;
            self.fov
                .head_for(fov.degrees(input.mode), fov.blend_seconds);
            self.aim_towards_mode();
        }
        let fov_degrees = self.fov.advance(seconds);
        let aim = self.aim.advance(seconds);
        let rig = &self.profile.rigs[self.rig];
        let view = input.view();
        let (position, rotation, inside_subject) = match &rig.view {
            RigView::FirstPerson(rig_view) => {
                let (position, rotation) = first_person(rig_view, subject, view);
                (position, rotation, false)
            }
            RigView::Orbit(rig_view) => {
                let (position, rotation) =
                    orbit(rig_view, subject, view, input.orbit.as_ref(), probe);
                (position, rotation, false)
            }
            RigView::Shoulder(rig_view) => {
                let (position, rotation, state) =
                    shoulder(rig_view, subject, view, aim, self.shoulder, probe, seconds);
                self.shoulder = Some(state);
                (
                    position,
                    rotation,
                    state.distance < rig_view.hide_subject_metres,
                )
            }
        };
        Ok(CameraPose {
            position,
            rotation,
            fov_degrees,
            near_clip: rig.near_clip,
            inside_subject,
        })
    }

    fn aim_towards_mode(&mut self) {
        let seconds = match &self.profile.rigs[self.rig].view {
            RigView::Shoulder(rig) => rig.aim_blend_seconds,
            RigView::FirstPerson(_) | RigView::Orbit(_) => 0.,
        };
        let target = if self.mode.aiming() { 1. } else { 0. };
        self.aim.head_for(target, seconds);
    }
}

impl Rig {
    /// The eye the rig places its camera from, so a runner can find a joint.
    pub fn eye_point(&self) -> &EyePoint {
        match &self.view {
            RigView::FirstPerson(view) => &view.eye,
            RigView::Shoulder(view) => &view.pivot,
            RigView::Orbit(Orbit {
                center: OrbitCenter::Eye { eye },
                ..
            }) => eye,
            RigView::Orbit(_) => &EyePoint::Subject,
        }
    }

    /// Whether the rig places its camera from the subject. An orbit round
    /// a fixed point that does not follow the view needs no subject.
    pub fn needs_subject(&self) -> bool {
        match &self.view {
            RigView::Orbit(view) => {
                view.follows_view || !matches!(view.center, OrbitCenter::Point { .. })
            }
            RigView::FirstPerson(_) | RigView::Shoulder(_) => true,
        }
    }
}

/// A subject's pose at `origin`, with its eye resolved for `rig`: raised by
/// `eye_height`, at the joint or on the scene object `anchors` finds; and
/// where the eye came from.
pub fn subject_pose(
    rig: &Rig,
    origin: Vec3,
    eye_height: f32,
    anchors: &dyn EyeAnchors,
) -> Result<(SubjectPose, EyeSource), String> {
    resolve_eye(rig.eye_point(), origin, eye_height, anchors)
}

//! The shot list a runner reads in capture mode, and the frame timing of
//! each shot.
//!
//! Steelgum owns every field a runner times or places: the shot's name,
//! the player's `position` and `stance`, the view's yaw and pitch,
//! `wait_frames`, the `input` script, the camera `rig` and its
//! `rig_orbit`. All other fields, such as `aim`, `orbit`, `pose` and the
//! game's declared shot fields, are checked against the runner's interface
//! and handed to the game in [`Shot::fields`].

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::{Map, Value};

use super::{CaptureError, CaptureInterface, SHOT_LIST_VERSION, check_shot};
use crate::camera::OrbitView;
use crate::identity;
use steelgum_platform::error_chain::ErrorChain;

/// Frames before the first shot, while models, textures and shaders load.
pub const WARM_UP_FRAMES: u32 = 240;
/// Frames a shot shows its view before the screenshot when it sets none.
const DEFAULT_WAIT_FRAMES: u32 = 45;
/// The pitch limit of a shot's view, in degrees either way.
const MAX_PITCH_DEGREES: f32 = 88.;

/// A checked shot list.
#[derive(Clone, Debug, PartialEq)]
pub struct ShotList {
    pub version: u32,
    /// Render into an image instead of a window. Version 2 only.
    pub offscreen: bool,
    pub shots: Vec<Shot>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Shot {
    /// File stem: lowercase letters, digits and hyphens.
    pub name: String,
    /// The player's feet on the ground, as world X and Z.
    pub position: [f32; 2],
    /// Facing in degrees. 0 looks towards -Z, 90 towards -X.
    #[serde(default)]
    pub yaw_degrees: f32,
    /// Up is positive, within ±88°.
    #[serde(default)]
    pub pitch_degrees: f32,
    /// A stance ID from the player's character profile, such as `crouch`,
    /// to place the player in. Without one the runner places the player in
    /// the profile's start stance. The runner refuses a stance the profile
    /// lacks or that does not fit where the player stands.
    #[serde(default)]
    pub stance: Option<String>,
    /// Frames to show the view before the screenshot. With `input`, these
    /// frames follow the script.
    #[serde(default = "default_wait")]
    pub wait_frames: u32,
    /// Scripted play after the player is placed.
    #[serde(default)]
    pub input: Vec<InputStep>,
    /// The camera rig to show the shot through, from the project's camera
    /// profile. Without one the runner shows the profile's default rig.
    #[serde(default)]
    pub rig: Option<String>,
    /// The yaw, pitch and distance to show an orbit `rig` from, in the
    /// rig's own terms. Needs `rig`.
    #[serde(default)]
    pub rig_orbit: Option<OrbitView>,
    /// Every other field, checked against the runner's interface, for the game to apply.
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

fn default_wait() -> u32 {
    DEFAULT_WAIT_FRAMES
}

/// One step of scripted play: hold these actions for `frames` frames.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct InputStep {
    /// Input action IDs from the project's `input` section. Empty waits.
    #[serde(default)]
    pub actions: Vec<String>,
    pub frames: u32,
    /// The turn over the whole step in degrees: yaw left and pitch up are positive.
    #[serde(default)]
    pub turn_degrees: [f32; 2],
    /// Save `<shot>.png` when this step ends.
    #[serde(default)]
    pub shot: Option<String>,
}

impl ShotList {
    /// Read a shot list and check it against the runner's own interface.
    pub fn parse(text: &str, interface: &CaptureInterface) -> Result<Self, CaptureError> {
        let request = |message: String| CaptureError::Request(message);
        let value = crate::json_text::parse_value(text.as_bytes())?;
        let Value::Object(mut list) = value else {
            return Err(request("The shot list must be an object".into()));
        };
        let version = match list.remove("version").as_ref().map(Value::as_u64) {
            Some(Some(version)) if (1..=u64::from(SHOT_LIST_VERSION)).contains(&version) => {
                version as u32
            }
            Some(Some(version)) => {
                return Err(request(format!(
                    "Shot list version {version} is unsupported; this runner reads 1 to {SHOT_LIST_VERSION}"
                )));
            }
            _ => return Err(request("The shot list needs a whole-number version".into())),
        };
        let offscreen = match list.remove("offscreen") {
            None => false,
            Some(Value::Bool(offscreen)) => offscreen,
            Some(_) => return Err(request("offscreen must be true or false".into())),
        };
        let Some(Value::Array(shots)) = list.remove("shots") else {
            return Err(request("The shot list needs a shots array".into()));
        };
        if let Some(field) = list.keys().next() {
            return Err(request(format!("Unknown shot list field {field:?}")));
        }
        if shots.is_empty() {
            return Err(request("The shot list has no shots".into()));
        }
        let version_1 = version == 1;
        if version_1 && offscreen {
            return Err(request("offscreen needs shot list version 2".into()));
        }
        // A version 1 list is checked as a version 1 runner would read it.
        let rules = if version_1 {
            CaptureInterface::version_1()
        } else {
            interface.clone()
        };
        let mut parsed = Vec::new();
        for shot in shots {
            let Value::Object(fields) = &shot else {
                return Err(request("Each shot must be an object".into()));
            };
            // Names the shot in errors; a missing name fails deserializing below.
            let name = match fields.get("name") {
                Some(Value::String(name)) => name.clone(),
                _ => "without a name".to_owned(),
            };
            let fail = |message: String| CaptureError::Shot {
                shot: name.clone(),
                message,
            };
            check_shot(&rules, fields).map_err(fail)?;
            let shot: Shot =
                serde_json::from_value(shot).map_err(|e| fail(ErrorChain(&e).to_string()))?;
            shot.check().map_err(|message| fail(message.into()))?;
            parsed.push(shot);
        }
        let list = Self {
            version,
            offscreen,
            shots: parsed,
        };
        list.check_names()?;
        Ok(list)
    }

    /// Every screenshot name is a file stem used once.
    fn check_names(&self) -> Result<(), CaptureError> {
        let mut names = BTreeSet::new();
        for name in self.screenshots() {
            if !identity::valid_file_stem(name) {
                return Err(CaptureError::Request(format!(
                    "Shot name {name:?} must use lowercase letters, digits and hyphens"
                )));
            }
            if !names.insert(name) {
                return Err(CaptureError::Request(format!(
                    "Shot name {name:?} is used twice"
                )));
            }
        }
        Ok(())
    }

    /// Every screenshot the list takes, in the order the runner saves them.
    pub fn screenshots(&self) -> impl Iterator<Item = &str> {
        self.shots.iter().flat_map(|shot| {
            shot.input
                .iter()
                .filter_map(|step| step.shot.as_deref())
                .chain(std::iter::once(shot.name.as_str()))
        })
    }
}

impl Shot {
    pub(super) fn check(&self) -> Result<(), &'static str> {
        if self
            .input
            .iter()
            .any(|step| step.frames == 0 || !step.turn_degrees.iter().all(|v| v.is_finite()))
        {
            return Err("input steps need at least one frame and a finite turn");
        }
        if !self.position.iter().all(|value| value.is_finite())
            || !self.yaw_degrees.is_finite()
            || !(-MAX_PITCH_DEGREES..=MAX_PITCH_DEGREES).contains(&self.pitch_degrees)
        {
            return Err("needs a finite position and yaw, and pitch within ±88°");
        }
        if self.stance.as_ref().is_some_and(String::is_empty) {
            return Err("stance must name a stance of the character profile");
        }
        Ok(())
    }

    /// Frames before the script starts: the warm-up on the first shot.
    pub fn lead(&self, first: bool) -> u32 {
        if first { WARM_UP_FRAMES } else { 0 }
    }

    /// The step playing on `frame` of this shot, counted from zero.
    pub fn step_at(&self, frame: u32, first: bool) -> Option<(usize, &InputStep)> {
        let mut at = frame.checked_sub(self.lead(first))?;
        for (index, step) in self.input.iter().enumerate() {
            if at < step.frames {
                return Some((index, step));
            }
            at -= step.frames;
        }
        None
    }

    /// The step that ends once `done` frames of this shot have played.
    pub fn step_ending(&self, done: u32, first: bool) -> Option<&InputStep> {
        let mut end = self.lead(first);
        self.input.iter().find(|step| {
            end += step.frames;
            end == done
        })
    }

    /// Frames before this shot's own screenshot.
    pub fn length(&self, first: bool) -> u32 {
        if self.input.is_empty() {
            return if first {
                self.wait_frames.max(WARM_UP_FRAMES)
            } else {
                self.wait_frames
            };
        }
        let script: u32 = self.input.iter().map(|step| step.frames).sum();
        self.lead(first) + script + self.wait_frames
    }

    /// The first frame whose time counts towards the shot's frame-time
    /// statistics: after the warm-up, or the last `wait_frames` of a first
    /// shot without a script, so loading never counts.
    pub fn measured_from(&self, first: bool) -> u32 {
        if self.input.is_empty() {
            self.length(first).saturating_sub(self.wait_frames)
        } else {
            self.lead(first)
        }
    }

    /// The view's yaw and pitch in degrees on `frame`, counted from zero:
    /// the shot's own view while the player is placed, then turning evenly
    /// through each step's `turn_degrees`.
    pub fn view_at(&self, frame: u32, first: bool) -> [f32; 2] {
        let mut view = [self.yaw_degrees, self.pitch_degrees];
        let Some(mut at) = frame.checked_sub(self.lead(first)) else {
            return view;
        };
        for step in &self.input {
            // A step's frame turns its share as it plays, so the last frame completes the turn.
            let share = (at + 1).min(step.frames) as f32 / step.frames as f32;
            view[0] += step.turn_degrees[0] * share;
            view[1] += step.turn_degrees[1] * share;
            if at < step.frames {
                break;
            }
            at -= step.frames;
        }
        view[1] = view[1].clamp(-MAX_PITCH_DEGREES, MAX_PITCH_DEGREES);
        view
    }

    /// Whether the runner still places the player on `frame`: always for a
    /// shot without a script, otherwise until the script starts.
    pub fn placing(&self, frame: u32, first: bool) -> bool {
        self.input.is_empty() || frame < self.lead(first)
    }

    /// A field the game reads, such as `aim` or a declared shot field.
    pub fn field(&self, id: &str) -> Option<&Value> {
        self.fields.get(id)
    }
}

#[cfg(test)]
#[path = "shot_list_tests.rs"]
mod tests;

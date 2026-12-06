//! The shot list a runner reads in capture mode, and the frame timing of
//! each shot.
//!
//! Steelgum owns every field a runner times or places: the shot's name,
//! the player's `position` and `stance`, the view's yaw and pitch,
//! `wait_frames`, the `input` script, the camera `rig` and its
//! `rig_orbit`. All other fields, such as `aim`, `orbit`, `pose` and the
//! game's declared shot fields, are checked against the runner's interface
//! and handed to the game in [`Shot::fields`].
//!
//! The list is the exchange kind `steelgum.capture-shot-list`: the editor
//! writes it and the runner of the same Steelgum build reads it.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{CaptureError, CaptureInterface, check_shot};
use crate::camera::OrbitView;
use crate::identity;
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};

/// Frames before the first shot, while models, textures and shaders load.
pub const WARM_UP_FRAMES: u32 = 240;
/// Frames a shot shows its view before the screenshot when it sets none.
const DEFAULT_WAIT_FRAMES: u32 = 45;
/// Focus objects one shot may name.
pub const MAX_FOCUS: usize = 16;
/// The pitch limit of a shot's view, in degrees either way.
const MAX_PITCH_DEGREES: f32 = 88.;

/// The shots a runner takes in capture mode.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ShotList {
    kind: String,
    version: u32,
    /// Render into an image instead of a window.
    pub offscreen: bool,
    pub shots: Vec<Shot>,
}

impl EngineKind for ShotList {
    const ID: KindId = KindId::new("steelgum.capture-shot-list");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Capture shot list";
    const DESCRIPTION: &'static str =
        "The shots a game runner takes in capture mode, written by the editor for steelgum_play.";
    const LOCATION: Location = Location::Exchange(
        "written to the capture folder by the editor and read by a game runner started with --capture",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    /// The rules that need no game: each shot's ranges and unique names.
    /// [`ShotList::parse`] also checks the shots against the game.
    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        let mut problems: Vec<Problem> = (self.shots.iter().enumerate())
            .filter_map(|(index, shot)| {
                shot.check().err().map(|message| Problem {
                    pointer: format!("/shots/{index}"),
                    message: message.to_owned(),
                })
            })
            .collect();
        if let Err(error) = self.check_names() {
            problems.push(Problem {
                pointer: "/shots".into(),
                message: steelgum_platform::error_chain::ErrorChain(&error).to_string(),
            });
        }
        problems
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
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
    /// Draw an ID pass beside each screenshot of this shot and report which
    /// scene objects it shows (see [`super::visibility`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub visibility: bool,
    /// Stable object IDs the shot is about. Each screenshot reports their
    /// visibility and warns when one is hidden, outside the frame or not
    /// drawn. Implies `visibility`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus: Vec<String>,
    /// Every other field, checked against the runner's interface, for the game to apply.
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

fn default_wait() -> u32 {
    DEFAULT_WAIT_FRAMES
}

/// One step of scripted play: hold these actions for `frames` frames.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shot: Option<String>,
}

impl ShotList {
    /// A list of checked shots with the header, for the runner to read.
    pub fn new(offscreen: bool, shots: Vec<Shot>) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            offscreen,
            shots,
        }
    }

    /// Read a shot list the editor wrote and check it against the runner's
    /// own interface. A list from another Steelgum build is refused.
    pub fn parse(text: &str, interface: &CaptureInterface) -> Result<Self, CaptureError> {
        let list: Self =
            crate::kinds::read_exchange(text.as_bytes()).map_err(CaptureError::List)?;
        if list.shots.is_empty() {
            return Err(CaptureError::Request("The shot list has no shots".into()));
        }
        for shot in &list.shots {
            let fail = |message: String| CaptureError::Shot {
                shot: shot.name.clone(),
                message,
            };
            check_shot(interface, &shot.fields).map_err(fail)?;
            shot.check().map_err(|message| fail(message.into()))?;
        }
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
        let unique: BTreeSet<_> = self.focus.iter().collect();
        if self.focus.len() > MAX_FOCUS
            || unique.len() < self.focus.len()
            || !self.focus.iter().all(|id| identity::valid_label(id))
        {
            return Err("focus must list up to 16 different stable object IDs");
        }
        Ok(())
    }

    /// Whether each screenshot of this shot carries a visibility report.
    pub fn reports_visibility(&self) -> bool {
        self.visibility || !self.focus.is_empty()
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

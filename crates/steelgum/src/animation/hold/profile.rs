//! The `steelgum.hold-profile` kind: how one body holds items.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::animation::figure::{Curl, Side};
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, NamedFile, Problem, Scope, TextLayout,
    Unheaded,
};

/// The registered kind ID, also written at the top of every hold profile.
pub const HOLD_PROFILE_KIND: KindId = KindId::new("steelgum.hold-profile");
const HOLD_PROFILE_VERSION: u32 = 1;
/// The most grasps or styles one profile may hold.
pub const MAX_PRESETS: usize = 32;

/// How a body holds items: its dominant side, hand size, grasps, where
/// its eye sits, and its hold styles. Items say where they are held in
/// `steelgum.hold-frames`; this says how the body reaches them.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldProfile {
    /// Always `steelgum.hold-profile`.
    pub kind: String,
    pub version: u32,
    /// The side whose hand takes an item's primary hand frame, whose
    /// shoulder braces it and whose eye sights along it.
    pub primary_side: Side,
    pub hand: HandSize,
    /// Digit curls by ID, which items' hand frames name.
    #[schemars(length(min = 1, max = MAX_PRESETS))]
    pub grasps: Vec<Grasp>,
    /// The grasp of a hand that holds nothing.
    pub open_grasp: String,
    pub reach: DigitReach,
    pub eye: Eye,
    pub head: HeadFit,
    /// Hold styles by ID, such as a shouldered aim.
    #[schemars(length(min = 1, max = MAX_PRESETS))]
    pub styles: Vec<HoldStyle>,
}

/// Half the hand's thickness and length, in metres: from the palm's
/// contact patch to the hand's middle, and from there back to the wrist.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HandSize {
    #[schemars(range(min = 0, max = 0.5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub half_thickness: f32,
    #[schemars(range(min = 0, max = 0.5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub half_length: f32,
}

/// A named curl of every digit.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Grasp {
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    pub curl: Curl,
}

/// How a digit's tip reaches a contact point on an item.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DigitReach {
    /// The tip lies beyond the last knuckle by this share of the segment
    /// before it.
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub tip_share: f32,
    /// Rounds of turning each knuckle toward the point, tip first.
    #[schemars(range(min = 1, max = 64))]
    pub passes: u32,
    /// The most a knuckle turns in one round.
    #[schemars(range(min = 0.1, max = 90))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub step_degrees: f32,
    /// How far a finger's knuckle bends from straight toward the palm:
    /// the least (negative bends it back) and the most. The thumb's base
    /// is a saddle, so it reaches without these limits.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub bend_degrees: [f32; 2],
    /// How far a finger's base knuckle swings sideways either way.
    #[schemars(range(min = 0, max = 90))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub spread_degrees: f32,
}

/// Where the dominant eye sits, in metres.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Eye {
    /// From the neck point when looking ahead: ahead, up, and toward the
    /// primary side.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub from_neck: [f32; 3],
    /// From the head segment's middle along a tilted head: up its axis and
    /// ahead of it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub from_head: [f32; 2],
}

/// How the head finds a tilt that puts the eye on a sight line: it tries
/// tilts up to `tilt_degrees` either way in `step_degrees` steps, and keeps
/// the one with the least neck stretch, bend, nod and cant.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeadFit {
    #[schemars(range(min = 0, max = 89))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub tilt_degrees: f32,
    #[schemars(range(min = 0.5, max = 30))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub step_degrees: f32,
    /// How much more a sideways cant costs than a nod.
    #[schemars(range(min = 0, max = 100))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub cant_stiffness: f32,
    /// The neck stretch, in metres, that costs as much as a radian of bend.
    #[schemars(range(min = 0.0001, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub stretch_metres: f32,
}

/// A posture for holding an item: how the body brings it up to aim or
/// carries it at the ready.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldStyle {
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// How far the primary and support shoulders rise, in metres, when
    /// standing at the aim.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub shoulder_lift: [f32; 2],
    /// How far the lower spine, then the chest, shoulders, neck and head,
    /// lean forward into an item at the aim, in metres. The torso from
    /// pelvis to neck should end up leaning forward, with the body's
    /// balance point over the feet.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub lean: [f32; 2],
    /// The shoulders' turn about the spine, support side forward, at the
    /// aim with a braced item.
    #[schemars(range(min = -90, max = 90))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub blade_degrees: f32,
    /// Where a braced item's brace point rests, from the primary shoulder
    /// along the torso: inward, up the spine and out of the chest, in
    /// metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub brace: [f32; 3],
    /// The brace point's further step along the aim, in metres, which
    /// keeps it on the shoulder's front when lying down.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub brace_along_aim: f32,
    /// With a braced item: the eye sits on the sight line at
    /// `cheek_weld` metres ahead of the brace point, but never nearer the
    /// sight than `sight_relief`.
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub sight_relief: f32,
    #[schemars(range(min = -2, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub cheek_weld: f32,
    pub unbraced: Unbraced,
    pub ready: Ready,
    pub elbow_poles: ElbowPoles,
}

/// Where each arm's elbow points: toward the primary side and up the aim.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ElbowPoles {
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub primary: [f32; 2],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub support: [f32; 2],
}

/// An item without a brace point, aimed from the eye.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Unbraced {
    /// The sight's distance ahead of the eye, in metres.
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub reach: f32,
    /// The highest the eye sits above the shoulders, lying down and
    /// upright, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub eye_above_shoulders: [f32; 2],
}

/// Carrying an item at the ready rather than aiming it.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Ready {
    /// The aim's drop below level for an upright body.
    #[schemars(range(min = -90, max = 90))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub pitch_degrees: f32,
    /// The share of the aim's shoulder lift and blade kept at the ready.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub share: f32,
    /// Where an unbraced item's primary hand frame sits: ahead of the
    /// chest point and up from it, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub carry: [f32; 2],
}

impl HoldProfile {
    pub fn grasp(&self, id: &str) -> Option<&Grasp> {
        self.grasps.iter().find(|grasp| grasp.id == id)
    }

    pub fn style(&self, id: &str) -> Option<&HoldStyle> {
        self.styles.iter().find(|style| style.id == id)
    }
}

impl EngineKind for HoldProfile {
    const ID: KindId = HOLD_PROFILE_KIND;
    const VERSION: u32 = HOLD_PROFILE_VERSION;
    const LABEL: &'static str = "Hold profile";
    const DESCRIPTION: &'static str = "How one body holds items: its dominant side, hand size, named digit grasps, where its eye sits, and hold styles that say how it braces, sights and carries an item at the aim or the ready. Items give their hand frames in a steelgum.hold-frames document.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        Vec::new()
    }

    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        super::checks::check_profile(self)
    }

    /// A hold profile names no files.
    fn named_files(&self) -> Vec<NamedFile> {
        Vec::new()
    }
}

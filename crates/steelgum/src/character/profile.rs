//! The `steelgum.character-profile` document: how a character moves.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::world::{BodyShape, MoveLimits};
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, NamedFile, Problem, Scope, TextLayout,
    Unheaded,
};

/// The registered kind ID, also written at the top of every profile.
pub const CHARACTER_PROFILE_KIND: KindId = KindId::new("steelgum.character-profile");
const CHARACTER_PROFILE_VERSION: u32 = 3;
/// The most stances or speed tiers one profile may hold.
pub const MAX_STANCES: usize = 16;
/// The fastest speed a tier may set, in metres per second.
pub const MAX_SPEED: f32 = 100.;

/// How one character moves: its stances, speeds, jump, traversal,
/// stamina and look.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CharacterProfile {
    /// Always `steelgum.character-profile`: profiles carry the file header
    /// from version 1.
    pub kind: String,
    pub version: u32,
    /// The body's postures, each with its own shape, eye height and speeds.
    #[schemars(length(min = 1, max = MAX_STANCES))]
    pub stances: Vec<Stance>,
    /// The stance the character starts in, and returns to when a toggled
    /// stance is toggled off.
    pub start_stance: String,
    /// The paces a character moves at, such as walk, run and sprint.
    #[schemars(length(min = 1, max = MAX_STANCES))]
    pub tiers: Vec<SpeedTier>,
    /// The pace used when no other tier's action is held.
    pub base_tier: String,
    /// The input actions that drive the character when a player controls it.
    pub controls: Controls,
    /// Downward acceleration while airborne, in metres per second squared.
    #[schemars(range(min = 0.1, max = 100))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub gravity: f32,
    /// The tallest step walked up without jumping, in metres. Anything
    /// taller is an obstacle to climb or vault.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub step_height: f32,
    /// The steepest slope walked up, in degrees.
    #[schemars(range(min = 0, max = 89))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub max_slope_degrees: f32,
    /// How far the body drops to stay on the ground over a small ledge or
    /// down a slope, in metres.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub snap_to_ground: f32,
    /// The share of a stance's acceleration available while airborne: 0
    /// keeps the take-off velocity, 1 steers as on the ground.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub air_control: f32,
    /// How far ahead of the body an obstacle may be to climb or vault it,
    /// in metres.
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub reach: f32,
    pub jump: Jump,
    pub climb: Climb,
    pub vault: Vault,
    pub stamina: StaminaModel,
    /// Named, timed stamina drains held by input actions, such as holding
    /// a breath to steady an aim.
    #[schemars(length(max = MAX_STANCES))]
    pub drains: Vec<StaminaDrain>,
    pub look: Look,
}

/// One posture of the body.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stance {
    /// A stable ID, such as `stand`, `crouch` or `prone`.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    pub shape: BodyShape,
    /// The eye above the feet, in metres, within the shape's height.
    #[schemars(range(min = 0, max = 20))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub eye_height: f32,
    /// Metres per second for each tier this stance moves at, by tier ID.
    /// Every stance has the base tier; a tier it lacks falls back to the
    /// base tier, as a crouching body cannot sprint.
    #[serde(serialize_with = "crate::json_text::stored_f32::map")]
    pub speeds: BTreeMap<String, f32>,
    /// How quickly the body reaches its speed and stops, in metres per
    /// second squared. A value of at least the speed divided by the tick
    /// length is instant.
    #[schemars(range(min = 0.1, max = 100000))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub acceleration: f32,
    /// Whether the jump action jumps, climbs and vaults in this stance.
    pub can_jump: bool,
}

/// A pace and what it does to stamina.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpeedTier {
    /// A stable ID, such as `walk`, `run` or `sprint`.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// Stamina gained per second while moving at this pace; a negative
    /// value drains it. A draining tier needs stamina in reserve. Zero
    /// without a stamina pool.
    #[schemars(range(min = -10000, max = 10000))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub stamina_per_second: f32,
    /// The movement directions the tier applies to. Outside them the body
    /// moves at the base tier, as a sprint works only moving forward.
    pub directions: TierDirections,
}

/// Which way the body must move for a tier to apply.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TierDirections {
    /// Every direction, and standing still.
    Any,
    /// Movement within `max_degrees` of the facing, either side. Standing
    /// still is outside the cone.
    Cone {
        /// The widest angle between the movement input and straight ahead,
        /// in degrees: 45 allows a forward diagonal, 90 a strafe.
        #[schemars(range(min = 0, max = 180))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        max_degrees: f32,
    },
}

/// Stamina spent for as long as some input actions are held, up to a
/// time limit, such as holding a breath.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StaminaDrain {
    /// A stable ID, such as `breath`, published while the drain runs.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// The input actions that hold the drain: it runs while every one is
    /// held. It starts only with stamina in reserve.
    #[schemars(length(min = 1, max = 4))]
    pub actions: Vec<String>,
    /// Stamina spent per second while the drain runs. Nothing recovers
    /// until it stops and the recovery delay passes.
    #[schemars(range(min = 0.001, max = 100000))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub stamina_per_second: f32,
    /// The longest the drain runs at once, in seconds. After it, or once
    /// stamina runs dry, the actions must be released before it runs again.
    #[schemars(range(min = 0.001, max = 3600))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub max_seconds: f32,
}

/// Input action IDs from the project's input map.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Controls {
    pub forward: String,
    pub back: String,
    pub left: String,
    pub right: String,
    /// The action that toggles each stance other than the start stance,
    /// by stance ID. Pressing it again returns to the start stance.
    pub stances: BTreeMap<String, String>,
    /// The action held for each tier other than the base tier, by tier ID.
    /// When several are held, the first tier in `tiers` wins.
    pub tiers: BTreeMap<String, String>,
    /// Input actions that lock a tier while any is held, by tier ID, such
    /// as aiming locking a sprint. The base tier cannot be locked.
    pub tier_locks: BTreeMap<String, Vec<String>>,
}

/// Leaving the ground under the character's own power.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Jump {
    None,
    /// Pressing `action` on the ground launches the body upwards at `speed`.
    /// With a climb or vault, the same action climbs or vaults instead
    /// when an obstacle allows it.
    Impulse {
        action: String,
        /// Take-off speed, in metres per second.
        #[schemars(range(min = 0.1, max = 100))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        speed: f32,
        #[schemars(range(min = 0, max = 10000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        stamina_cost: f32,
    },
}

/// How long each part of a climb or vault takes, in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TraversalSeconds {
    /// Rising from the feet to clear the obstacle's top.
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub rise: f32,
    /// Moving across the top.
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub cross: f32,
    /// Settling onto the landing.
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub drop: f32,
}

/// Climbing onto a ledge: the jump action pressed while standing still in
/// front of an obstacle whose top is within reach.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Climb {
    None,
    Ledge {
        /// The highest top climbed, above the feet, in metres. The lowest is
        /// the step height.
        #[schemars(range(min = 0, max = 20))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        max_height: f32,
        /// How far past the obstacle's face the body ends up, in metres.
        #[schemars(range(min = 0, max = 10))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        forward: f32,
        /// The gap kept above the top while crossing it, in metres.
        #[schemars(range(min = 0, max = 2))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        clearance: f32,
        seconds: TraversalSeconds,
        #[schemars(range(min = 0, max = 10000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        stamina_cost: f32,
    },
}

/// Vaulting over an obstacle: the jump action pressed while moving forward
/// at an obstacle with lower ground beyond it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Vault {
    None,
    Over {
        /// The highest top vaulted, above the feet, in metres.
        #[schemars(range(min = 0, max = 20))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        max_height: f32,
        /// The deepest obstacle vaulted, from its near face to its far face, in metres.
        #[schemars(range(min = 0.01, max = 20))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        max_depth: f32,
        /// The furthest the landing may lie below the take-off, in metres.
        #[schemars(range(min = 0, max = 20))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        max_drop: f32,
        /// How far past the far face the body lands, in metres.
        #[schemars(range(min = 0, max = 10))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        beyond: f32,
        /// The gap kept above the top while crossing it, in metres.
        #[schemars(range(min = 0, max = 2))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        clearance: f32,
        seconds: TraversalSeconds,
        #[schemars(range(min = 0, max = 10000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        stamina_cost: f32,
    },
}

/// Effort spent on draining tiers, jumps, climbs and vaults.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StaminaModel {
    /// Effort is free: every tier rate and cost is zero.
    None,
    Pool {
        /// The full amount; the character starts full.
        #[schemars(range(min = 0.01, max = 100000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        pool: f32,
        /// Gained per second while standing still on the ground.
        #[schemars(range(min = 0, max = 100000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        idle_per_second: f32,
        /// After any drain or cost, nothing recovers for this long.
        #[schemars(range(min = 0, max = 600))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        recovery_delay_seconds: f32,
        /// After the pool runs dry, draining tiers stay locked until it
        /// recovers to this amount.
        #[schemars(range(min = 0, max = 100000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        ready_at: f32,
    },
}

/// How the view turns.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Look {
    /// The character keeps its facing, as under a fixed overhead camera.
    Fixed,
    /// Mouse motion and scripted turns turn the body and tilt the view.
    Free {
        /// Degrees turned per pixel of mouse motion, before the player's
        /// own sensitivity.
        #[schemars(range(min = 0.0001, max = 10))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        degrees_per_pixel: f32,
        /// The lowest and highest pitch, in degrees: up is positive.
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        pitch_degrees: [f32; 2],
        free_look: FreeLook,
    },
}

/// Turning only the head while an action is held, keeping the body's
/// facing, as when glancing around while walking on.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FreeLook {
    /// Look always turns the body.
    None,
    /// While `action` is held, look turns the head within its limits; once
    /// released, the head eases back to the body's facing.
    Held {
        action: String,
        /// The furthest the head turns left or right of the body, in degrees.
        #[schemars(range(min = 0, max = 180))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        yaw_degrees: f32,
        /// The lowest and highest head pitch from the body's, in degrees:
        /// up is positive. The view's total pitch stays within the look's
        /// `pitch_degrees`.
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        pitch_degrees: [f32; 2],
        /// How fast the head eases back once released: the share of the
        /// remaining angle left after a second is `exp(-return_per_second)`.
        #[schemars(range(min = 0.01, max = 1000))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        return_per_second: f32,
    },
}

impl CharacterProfile {
    pub fn stance(&self, id: &str) -> Option<&Stance> {
        self.stances.iter().find(|stance| stance.id == id)
    }

    pub fn tier(&self, id: &str) -> Option<&SpeedTier> {
        self.tiers.iter().find(|tier| tier.id == id)
    }

    pub fn drain(&self, id: &str) -> Option<&StaminaDrain> {
        self.drains.iter().find(|drain| drain.id == id)
    }

    /// The limits the physics applies to every move.
    pub fn move_limits(&self) -> MoveLimits {
        MoveLimits {
            max_step: self.step_height,
            max_slope_degrees: self.max_slope_degrees,
            snap_to_ground: self.snap_to_ground,
        }
    }

    /// Every input action the profile names, with the JSON Pointer that names it.
    pub fn actions(&self) -> Vec<(String, &str)> {
        let controls = &self.controls;
        let mut actions = vec![
            ("/controls/forward".to_owned(), controls.forward.as_str()),
            ("/controls/back".to_owned(), controls.back.as_str()),
            ("/controls/left".to_owned(), controls.left.as_str()),
            ("/controls/right".to_owned(), controls.right.as_str()),
        ];
        for (group, map) in [("stances", &controls.stances), ("tiers", &controls.tiers)] {
            actions.extend(
                map.iter()
                    .map(|(id, action)| (format!("/controls/{group}/{id}"), action.as_str())),
            );
        }
        for (tier, held) in &controls.tier_locks {
            actions.extend(held.iter().enumerate().map(|(index, action)| {
                (
                    format!("/controls/tier_locks/{tier}/{index}"),
                    action.as_str(),
                )
            }));
        }
        if let Jump::Impulse { action, .. } = &self.jump {
            actions.push(("/jump/action".to_owned(), action.as_str()));
        }
        if let Look::Free {
            free_look: FreeLook::Held { action, .. },
            ..
        } = &self.look
        {
            actions.push(("/look/free_look/action".to_owned(), action.as_str()));
        }
        for (index, drain) in self.drains.iter().enumerate() {
            actions.extend(drain.actions.iter().enumerate().map(|(held, action)| {
                (format!("/drains/{index}/actions/{held}"), action.as_str())
            }));
        }
        actions
    }
}

impl EngineKind for CharacterProfile {
    const ID: KindId = CHARACTER_PROFILE_KIND;
    const VERSION: u32 = CHARACTER_PROFILE_VERSION;
    const LABEL: &'static str = "Character profile";
    const DESCRIPTION: &'static str = "How a character moves: stances with a capsule or box shape, eye height, speeds per tier and acceleration; speed tiers such as walk and sprint with their stamina drain or recovery and the directions they apply in; input actions, including actions that lock a tier; timed stamina drains held by actions; gravity, step height, slope and reach; jump, climb and vault limits; a stamina pool with exhaustion lockout; and look limits, sensitivity and free look that turns only the head.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![
            Migration {
                from: 1,
                upgrade: super::migrations::tier_rules_and_drains,
            },
            Migration {
                from: 2,
                upgrade: super::migrations::free_look,
            },
        ]
    }

    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        super::checks::check(self)
    }

    /// A character profile names no files.
    fn named_files(&self) -> Vec<NamedFile> {
        Vec::new()
    }
}

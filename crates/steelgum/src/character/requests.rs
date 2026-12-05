//! Commands a runner declares for its player character, so a playtest
//! route, an agent or a game's own rule can lock tiers, hold stamina
//! drains and suspend the character without game code.
//!
//! ```json
//! {"command": "character-lock-tier", "arguments": {"tier": "sprint", "source": "carry"}}
//! {"command": "character-hold-input", "arguments": {"source": "overview"}}
//! {"command": "character-suspend", "arguments": {}}
//! {"command": "character-resume", "arguments": {"feet": [4, 0, -2]}}
//! ```

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::declaration::CommandKey;

/// A tier lock held by a named source.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TierLockRequest {
    /// The tier ID from the character's profile.
    #[schemars(length(min = 1, max = 64))]
    pub tier: String,
    /// Who holds the lock, such as `carry` or an item ID. The tier stays
    /// locked until every source that locked it unlocks it.
    #[schemars(length(min = 1, max = 64))]
    pub source: String,
}

/// An input hold by a named source.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputHoldRequest {
    /// Who holds the input, such as `overview` or `knockdown`. Input stays
    /// held until every source that held it releases it.
    #[schemars(length(min = 1, max = 64))]
    pub source: String,
}

/// A stamina drain by its ID in the character's profile.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrainRequest {
    #[schemars(length(min = 1, max = 64))]
    pub drain: String,
}

/// No arguments.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NoArguments {}

/// Where a resumed character stands.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResumeRequest {
    /// The feet in world space, in metres, such as a vehicle's exit point.
    pub feet: [f32; 3],
}

pub const LOCK_TIER_COMMAND: CommandKey<TierLockRequest> = CommandKey::new(
    "character-lock-tier",
    "Lock a speed tier of the player character on behalf of a named source: it moves at the base tier instead until every source unlocks it.",
);
pub const UNLOCK_TIER_COMMAND: CommandKey<TierLockRequest> = CommandKey::new(
    "character-unlock-tier",
    "Release a source's lock on a speed tier of the player character.",
);
pub const START_DRAIN_COMMAND: CommandKey<DrainRequest> = CommandKey::new(
    "character-start-drain",
    "Hold a stamina drain of the player character, as its actions would, until character-stop-drain. Its time limit still applies.",
);
pub const STOP_DRAIN_COMMAND: CommandKey<DrainRequest> = CommandKey::new(
    "character-stop-drain",
    "Release a stamina drain held by character-start-drain.",
);
pub const HOLD_INPUT_COMMAND: CommandKey<InputHoldRequest> = CommandKey::new(
    "character-hold-input",
    "Stop the player's movement, look, jump and stance input reaching the player character on behalf of a named source; it still falls, collides and rides platforms until every source releases it.",
);
pub const RELEASE_INPUT_COMMAND: CommandKey<InputHoldRequest> = CommandKey::new(
    "character-release-input",
    "Release a source's hold on the player character's input.",
);
pub const SUSPEND_COMMAND: CommandKey<NoArguments> = CommandKey::new(
    "character-suspend",
    "Take the player character out of the world, as when it sits in a vehicle. It keeps its stance, look and stamina, which recovers as at rest.",
);
pub const RESUME_COMMAND: CommandKey<ResumeRequest> = CommandKey::new(
    "character-resume",
    "Bring a suspended player character back at rest with its feet at a point, keeping its look.",
);

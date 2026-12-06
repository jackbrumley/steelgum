//! Character controller: how a body walks, jumps, climbs and vaults.
//!
//! A character's movement is data: a document of the registered kind
//! `steelgum.character-profile` ([`CharacterProfile`]), listed in
//! `steelgum.json` `data_documents`. It names the body's stances (a capsule
//! or box shape, an eye height, a speed per tier and an acceleration), the
//! speed tiers (walk, run, sprint and so on, each draining or recovering
//! stamina and limited to some movement directions), the input actions
//! that drive and lock them, timed stamina drains held by actions such as
//! a held breath, gravity, the step height, slope and reach, the jump,
//! climb and vault limits, the stamina pool and its exhaustion lockout,
//! and the look limits and sensitivity.
//!
//! [`CharacterMotor`] runs the rules. It is a deterministic state machine
//! (grounded, airborne, climbing, vaulting, suspended) stepped once per
//! tick from an [`Intent`] and the collision queries of a [`CharacterWorld`], which
//! `steelgum-physics` implements over scene colliders. This module has no
//! renderer or physics; the runner kit's character plugin drives a game's
//! player with it.

use std::path::{Path, PathBuf};

use crate::declaration::StateKey;
use crate::kinds::{KindContext, NamedFiles};
use steelgum_platform::error_chain::ErrorChain;

mod checks;
mod drains;
mod input_holds;
mod launch;
mod look;
mod migrations;
mod motor;
mod profile;
mod requests;
mod stamina;
mod tier_locks;
mod tiers;
mod traversal;
mod world;

pub use input_holds::InputHolds;
pub use motor::{CharacterMotor, Intent, MotionPhase, MotorEvent, StanceError};
pub use profile::{
    CHARACTER_PROFILE_KIND, CharacterProfile, Climb, Controls, FreeLook, Jump, Look, MAX_SPEED,
    MAX_STANCES, SpeedTier, StaminaDrain, StaminaModel, Stance, TierDirections, TraversalSeconds,
    Vault,
};
pub use requests::{
    DrainRequest, HOLD_INPUT_COMMAND, InputHoldRequest, LOCK_TIER_COMMAND, NoArguments,
    RELEASE_INPUT_COMMAND, RESUME_COMMAND, ResumeRequest, START_DRAIN_COMMAND, STOP_DRAIN_COMMAND,
    SUSPEND_COMMAND, TierLockRequest, UNLOCK_TIER_COMMAND,
};
pub use tier_locks::TierLocks;
pub use world::{
    Body, BodyMove, BodyShape, CharacterWorld, GroundContact, MoveLimits, POSITION_QUANTUM,
    WORLD_EXTENT,
};

/// The player character's stance, as runners publish it.
pub const STANCE_STATE: StateKey<String> =
    StateKey::new("character.stance", "The player character's stance ID.");
/// What the player character is doing.
pub const MOTION_STATE: StateKey<MotionPhase> = StateKey::new(
    "character.motion",
    "What the player character is doing: grounded, airborne, climbing or vaulting.",
);
/// The speed tier the player character moves at.
pub const TIER_STATE: StateKey<String> = StateKey::new(
    "character.tier",
    "The speed tier the player character moves at.",
);
/// How fast the player character covers ground.
pub const SPEED_STATE: StateKey<f32> = StateKey::new(
    "character.speed",
    "The player character's horizontal speed over the last tick, in metres per second.",
);
/// The stamina left, or null without a pool.
pub const STAMINA_STATE: StateKey<Option<f32>> = StateKey::new(
    "character.stamina",
    "The player character's stamina left, or null when its profile has no stamina pool.",
);
/// The stamina drains running now.
pub const DRAINING_STATE: StateKey<Vec<String>> = StateKey::new(
    "character.draining",
    "The IDs of the player character's stamina drains running now, such as a held breath.",
);
/// The speed tiers locked now.
pub const LOCKED_TIERS_STATE: StateKey<Vec<String>> = StateKey::new(
    "character.locked-tiers",
    "The IDs of the player character's speed tiers locked now, by input actions or other sources.",
);
/// The sources holding the player character's input now.
pub const INPUT_HOLDS_STATE: StateKey<Vec<String>> = StateKey::new(
    "character.input-holds",
    "The sources holding the player character's input now, such as an overview camera: while any does, it ignores movement, look, jump and stance input but still falls and collides.",
);
/// Where the player character looks, body and head together.
pub const VIEW_STATE: StateKey<[f32; 2]> = StateKey::new(
    "character.view",
    "Where the player character looks, [yaw, pitch] in degrees: the body's facing and pitch plus the head's free look turn.",
);
/// Whether the player character stands on the ground.
pub const GROUNDED_STATE: StateKey<bool> = StateKey::new(
    "character.grounded",
    "Whether the player character stands on the ground.",
);

/// A character profile the project lists, by its `data_documents` ID.
#[derive(Clone, Debug, PartialEq)]
pub struct ListedProfile {
    pub id: String,
    /// The project-relative file.
    pub path: PathBuf,
    pub profile: CharacterProfile,
}

/// Every character profile the project lists, loaded and checked.
pub fn load_profiles(root: &Path) -> Result<Vec<ListedProfile>, String> {
    let listings = crate::documents::list(root).map_err(|error| ErrorChain(&error).to_string())?;
    let mut profiles = Vec::new();
    for listing in listings {
        if listing.kind != CHARACTER_PROFILE_KIND.as_str() {
            continue;
        }
        let profile = load_profile(root, &listing.path)?;
        profiles.push(ListedProfile {
            id: listing.document,
            path: listing.path,
            profile,
        });
    }
    Ok(profiles)
}

/// One profile file, checked.
pub fn load_profile(root: &Path, path: &Path) -> Result<CharacterProfile, String> {
    let shown = |error: &(dyn std::error::Error + 'static)| {
        format!("{}: {}", path.display(), ErrorChain(error))
    };
    let file = crate::project::resolve_project_path(root, path).map_err(|error| shown(&error))?;
    let text = std::fs::read_to_string(&file).map_err(|error| shown(&error))?;
    parse_profile(&text, path)
}

/// A profile from JSON text, checked as a document at `path`.
pub fn parse_profile(text: &str, path: &Path) -> Result<CharacterProfile, String> {
    let shown = |error: &(dyn std::error::Error + 'static)| {
        format!("{}: {}", path.display(), ErrorChain(error))
    };
    let value = crate::json_text::parse_value(text.as_bytes()).map_err(|error| shown(&error))?;
    crate::kinds::load::<CharacterProfile>(
        value,
        &KindContext {
            root: Path::new("."),
            document: path,
            named_files: NamedFiles::Skip,
        },
    )
    .map_err(|error| shown(&error))
}

#[cfg(test)]
mod drain_tests;
#[cfg(test)]
mod look_tests;
#[cfg(test)]
mod motor_tests;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod stance_tests;
#[cfg(test)]
mod suspend_tests;
#[cfg(test)]
mod tier_tests;

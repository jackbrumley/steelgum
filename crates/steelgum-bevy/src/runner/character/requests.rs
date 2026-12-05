//! The character commands the runner declares: tier locks and input holds
//! from a named source, held stamina drains, and suspending and resuming
//! the character. Each calls the same operation a game's own system
//! would, on [`Character::tier_locks`], [`Character::input_holds`] or
//! [`CharacterMotion`].

use bevy::prelude::*;
use steelgum::character::{
    CharacterProfile, DrainRequest, HOLD_INPUT_COMMAND, LOCK_TIER_COMMAND, RELEASE_INPUT_COMMAND,
    RESUME_COMMAND, START_DRAIN_COMMAND, STOP_DRAIN_COMMAND, SUSPEND_COMMAND, TierLockRequest,
    UNLOCK_TIER_COMMAND,
};

use super::super::commands::GameCommand;
use super::{Character, CharacterEvent, CharacterMotion, CharacterProfiles};

/// Apply this tick's character commands to the player character.
pub(super) fn apply(
    mut commands: MessageReader<GameCommand>,
    profiles: Res<CharacterProfiles>,
    mut characters: Query<(Entity, &mut Character, &mut CharacterMotion)>,
    mut events: MessageWriter<CharacterEvent>,
) {
    for command in commands.read() {
        let Some(result) = apply_one(command, &profiles, &mut characters, &mut events) else {
            continue;
        };
        if let Err(problem) = result {
            steelgum_platform::log::error(format_args!(
                "Steelgum runner: command {:?} did nothing: {problem}",
                command.name
            ));
        }
    }
}

/// `None` when the command is not a character command.
fn apply_one(
    command: &GameCommand,
    profiles: &CharacterProfiles,
    characters: &mut Query<(Entity, &mut Character, &mut CharacterMotion)>,
    events: &mut MessageWriter<CharacterEvent>,
) -> Option<Result<(), String>> {
    let character_command = [
        LOCK_TIER_COMMAND.name(),
        UNLOCK_TIER_COMMAND.name(),
        START_DRAIN_COMMAND.name(),
        STOP_DRAIN_COMMAND.name(),
        SUSPEND_COMMAND.name(),
        RESUME_COMMAND.name(),
        HOLD_INPUT_COMMAND.name(),
        RELEASE_INPUT_COMMAND.name(),
    ]
    .contains(&command.name.as_str());
    if !character_command {
        return None;
    }
    let Ok((entity, mut character, mut motion)) = characters.single_mut() else {
        return Some(Err(
            "there is not exactly one character with a motor".to_owned()
        ));
    };
    if let Some(request) = command.read(LOCK_TIER_COMMAND) {
        return Some(request.and_then(|request| {
            known_tier(profiles, &character, &request)?;
            character.tier_locks.lock(&request.tier, &request.source);
            Ok(())
        }));
    }
    if let Some(request) = command.read(UNLOCK_TIER_COMMAND) {
        return Some(request.and_then(|request| {
            if character.tier_locks.unlock(&request.tier, &request.source) {
                Ok(())
            } else {
                Err(format!(
                    "source {:?} holds no lock on tier {:?}",
                    request.source, request.tier
                ))
            }
        }));
    }
    if let Some(request) = command.read(START_DRAIN_COMMAND) {
        return Some(request.and_then(|request| {
            known_drain(profiles, &character, &request)?;
            character.held_drains.insert(request.drain);
            Ok(())
        }));
    }
    if let Some(request) = command.read(STOP_DRAIN_COMMAND) {
        return Some(request.and_then(|request| {
            if character.held_drains.remove(&request.drain) {
                Ok(())
            } else {
                Err(format!("drain {:?} is not held", request.drain))
            }
        }));
    }
    if let Some(request) = command.read(HOLD_INPUT_COMMAND) {
        return Some(request.map(|request| {
            character.input_holds.hold(&request.source);
        }));
    }
    if let Some(request) = command.read(RELEASE_INPUT_COMMAND) {
        return Some(request.and_then(|request| {
            if character.input_holds.release(&request.source) {
                Ok(())
            } else {
                Err(format!("source {:?} holds no input", request.source))
            }
        }));
    }
    if let Some(request) = command.read(SUSPEND_COMMAND) {
        return Some(request.map(|_| {
            let happened = motion.suspend();
            events.write_batch(
                happened
                    .into_iter()
                    .map(|event| CharacterEvent { entity, event }),
            );
        }));
    }
    command
        .read(RESUME_COMMAND)
        .map(|request| request.map(|request| motion.resume(request.feet)))
}

/// The character's loaded profile.
fn profile<'a>(
    profiles: &'a CharacterProfiles,
    character: &Character,
) -> Result<&'a CharacterProfile, String> {
    profiles
        .get(&character.profile)
        .ok_or_else(|| format!("character profile {:?} is not loaded", character.profile))
}

/// A held drain is one the character's profile has.
fn known_drain(
    profiles: &CharacterProfiles,
    character: &Character,
    request: &DrainRequest,
) -> Result<(), String> {
    if profile(profiles, character)?
        .drain(&request.drain)
        .is_some()
    {
        Ok(())
    } else {
        Err(format!(
            "{:?} is not a drain of character profile {:?}",
            request.drain, character.profile
        ))
    }
}

/// A lock names a tier the character's profile has.
fn known_tier(
    profiles: &CharacterProfiles,
    character: &Character,
    request: &TierLockRequest,
) -> Result<(), String> {
    if profile(profiles, character)?.tier(&request.tier).is_some() {
        Ok(())
    } else {
        Err(format!(
            "{:?} is not a tier of character profile {:?}",
            request.tier, character.profile
        ))
    }
}

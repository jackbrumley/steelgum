//! Leaving the ground on the jump action: a climb when standing still at
//! a ledge, a vault when moving forward at an obstacle, otherwise a jump.

use super::motor::{Intent, MotorEvent};
use super::profile::{CharacterProfile, Climb, Jump, Vault};
use super::traversal::{Reach, Traversal, plan_climb, plan_vault};
use super::world::{Body, CharacterWorld};

/// What the jump action starts.
pub(super) enum Launch {
    Climb(Traversal),
    Vault(Traversal),
    /// Leave the ground upwards at this speed, in metres per second.
    Jump(f32),
}

impl Launch {
    /// The stamina it costs and the event it reports.
    pub(super) fn cost(&self, profile: &CharacterProfile) -> (f32, MotorEvent) {
        match self {
            Self::Climb(_) => (climb_cost(profile), MotorEvent::ClimbStarted),
            Self::Vault(_) => (vault_cost(profile), MotorEvent::VaultStarted),
            Self::Jump(_) => match profile.jump {
                Jump::Impulse { stamina_cost, .. } => (stamina_cost, MotorEvent::Jumped),
                Jump::None => (0., MotorEvent::Jumped),
            },
        }
    }
}

/// What the jump action starts for a grounded `body` facing `heading`,
/// or `None` when the profile has no jump or the stance cannot jump.
pub(super) fn plan(
    profile: &CharacterProfile,
    intent: &Intent,
    body: Body,
    heading: [f32; 2],
    world: &impl CharacterWorld,
    seconds: f32,
) -> Option<Launch> {
    let Jump::Impulse { speed, .. } = profile.jump else {
        return None;
    };
    let [right, forward] = intent.movement;
    let traversal = if forward > 0. {
        vault(profile, body, heading, world, seconds).map(Launch::Vault)
    } else if right == 0. && forward == 0. {
        climb(profile, body, heading, world, seconds).map(Launch::Climb)
    } else {
        None
    };
    Some(traversal.unwrap_or(Launch::Jump(speed)))
}

fn climb_cost(profile: &CharacterProfile) -> f32 {
    match profile.climb {
        Climb::Ledge { stamina_cost, .. } => stamina_cost,
        Climb::None => 0.,
    }
}

fn vault_cost(profile: &CharacterProfile) -> f32 {
    match profile.vault {
        Vault::Over { stamina_cost, .. } => stamina_cost,
        Vault::None => 0.,
    }
}

fn climb(
    profile: &CharacterProfile,
    body: Body,
    heading: [f32; 2],
    world: &impl CharacterWorld,
    seconds: f32,
) -> Option<Traversal> {
    let Climb::Ledge {
        max_height,
        forward,
        clearance,
        seconds: phases,
        ..
    } = profile.climb
    else {
        return None;
    };
    let reach = Reach {
        step_height: profile.step_height,
        reach: profile.reach,
        max_height,
        clearance,
        seconds: phases,
    };
    plan_climb(world, body, heading, &reach, forward, seconds)
}

fn vault(
    profile: &CharacterProfile,
    body: Body,
    heading: [f32; 2],
    world: &impl CharacterWorld,
    seconds: f32,
) -> Option<Traversal> {
    let Vault::Over {
        max_height,
        max_depth,
        max_drop,
        beyond,
        clearance,
        seconds: phases,
        ..
    } = profile.vault
    else {
        return None;
    };
    let reach = Reach {
        step_height: profile.step_height,
        reach: profile.reach,
        max_height,
        clearance,
        seconds: phases,
    };
    plan_vault(
        world,
        body,
        heading,
        &reach,
        [max_depth, max_drop, beyond],
        seconds,
    )
}

//! Choosing the speed tier a body moves at this tick.

use super::motor::Intent;
use super::profile::{CharacterProfile, Stance, TierDirections};
use super::stamina::Stamina;

/// The held tier when it applies, otherwise the base tier. A held tier
/// applies when the stance has a speed for it, stamina allows it, nothing
/// locks it and the movement lies within its directions.
pub(super) fn choose<'a>(
    profile: &'a CharacterProfile,
    stance: &Stance,
    stamina: &Stamina,
    intent: &'a Intent,
) -> &'a str {
    let movement = movement(intent);
    let applies = |id: &str| {
        stance.speeds.contains_key(id)
            && !intent.locked_tiers.contains(id)
            && profile.tier(id).is_some_and(|tier| {
                stamina.allows(&profile.stamina, tier.stamina_per_second)
                    && within(tier.directions, movement)
            })
    };
    intent
        .tier
        .as_deref()
        .filter(|id| applies(id))
        .unwrap_or(&profile.base_tier)
}

/// The movement intent `[right, forward]`, each clamped to -1 to 1, with
/// anything not finite read as no input.
pub(super) fn movement(intent: &Intent) -> [f32; 2] {
    intent.movement.map(|axis| {
        if axis.is_finite() {
            axis.clamp(-1., 1.)
        } else {
            0.
        }
    })
}

/// Whether movement `[right, forward]` lies within a tier's directions.
fn within(directions: TierDirections, [right, forward]: [f32; 2]) -> bool {
    match directions {
        TierDirections::Any => true,
        TierDirections::Cone { max_degrees } => {
            let length = right.hypot(forward);
            length > 0. && forward / length >= max_degrees.to_radians().cos()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORWARD_CONE: TierDirections = TierDirections::Cone { max_degrees: 60. };

    #[test]
    fn a_cone_allows_forward_and_forward_diagonals_only() {
        assert!(within(FORWARD_CONE, [0., 1.]), "straight ahead");
        assert!(within(FORWARD_CONE, [1., 1.]), "a forward diagonal");
        assert!(within(FORWARD_CONE, [-0.5, 0.9]), "a shallow analog angle");
        assert!(!within(FORWARD_CONE, [1., 0.]), "a strafe");
        assert!(!within(FORWARD_CONE, [0., -1.]), "a backpedal");
        assert!(!within(FORWARD_CONE, [-1., -1.]), "a backward diagonal");
        assert!(!within(FORWARD_CONE, [1., 0.5]), "wider than the cone");
        assert!(!within(FORWARD_CONE, [0., 0.]), "standing still");
    }

    #[test]
    fn any_direction_includes_standing_still() {
        for movement in [[0., 0.], [0., -1.], [1., 0.]] {
            assert!(within(TierDirections::Any, movement));
        }
        let all_round = TierDirections::Cone { max_degrees: 180. };
        assert!(within(all_round, [0., -1.]));
        assert!(!within(all_round, [0., 0.]));
    }
}

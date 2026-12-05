//! The player's intent for a fixed tick: what the profile's actions,
//! the latched presses and look turns ask for, and how far the platform
//! the character stands on carried it since the last tick.

use steelgum::character::Intent;

use super::profiles::Controls;
use super::{CharacterMotion, PendingInput};
use crate::input::InputActions;
use crate::runner::cursor::CursorCapture;
use crate::runner::logic::SceneLogic;

/// The intent from the profile's actions, when play input is live.
pub(super) fn intent(
    input: Option<&InputActions>,
    capture: &CursorCapture,
    controls: &Controls,
    pending: &PendingInput,
) -> Intent {
    let mut intent = Intent {
        look_degrees: pending.look_degrees,
        look_pixels: pending.look_pixels,
        ..Intent::default()
    };
    let Some(input) = input.filter(|_| capture.playing()) else {
        return intent;
    };
    intent.movement = [
        input.axis(controls.left, controls.right),
        input.axis(controls.back, controls.forward),
    ];
    intent.jump = controls
        .jump
        .is_some_and(|jump| pending.pressed.contains(&jump));
    intent.toggle_stance = controls
        .stances
        .iter()
        .find(|(_, action)| pending.pressed.contains(action))
        .map(|(stance, _)| stance.clone());
    intent.tier = controls
        .tiers
        .iter()
        .find(|(_, action)| input.pressed(*action))
        .map(|(tier, _)| tier.clone());
    intent.locked_tiers = controls
        .tier_locks
        .iter()
        .filter(|(_, actions)| actions.iter().any(|action| input.pressed(*action)))
        .map(|(tier, _)| tier.clone())
        .collect();
    intent.free_look = controls
        .free_look
        .is_some_and(|action| input.pressed(action));
    intent.drains = controls
        .drains
        .iter()
        .filter(|(_, actions)| actions.iter().all(|action| input.pressed(*action)))
        .map(|(drain, _)| drain.clone())
        .collect();
    intent
}

/// How far the object the character stands on moved since the last tick.
pub(super) fn carry(motion: &mut CharacterMotion, logic: Option<&SceneLogic>) -> [f32; 3] {
    let Some(logic) = logic else {
        return [0.; 3];
    };
    let now = motion.motor.ground().and_then(|id| {
        let object = logic.scene().object(id)?;
        Some((id.to_owned(), logic.position(object)))
    });
    let moved = platform_motion(motion.platform.as_ref(), now.as_ref());
    motion.platform = now;
    moved
}

/// How far the platform moved between two ticks: nothing when the
/// character stepped onto another object or off the ground.
fn platform_motion(
    before: Option<&(String, [f32; 3])>,
    now: Option<&(String, [f32; 3])>,
) -> [f32; 3] {
    match (before, now) {
        (Some((before, from)), Some((after, to))) if before == after => {
            std::array::from_fn(|axis| to[axis] - from[axis])
        }
        _ => [0.; 3],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_platform_stood_on_since_the_last_tick_carries() {
        let lift = |height: f32| ("lift".to_owned(), [0., height, 0.]);
        let raised = platform_motion(Some(&lift(1.)), Some(&lift(1.25)));
        assert_eq!(raised, [0., 0.25, 0.]);
        let other = ("floor".to_owned(), [0., 0., 0.]);
        assert_eq!(platform_motion(Some(&lift(1.)), Some(&other)), [0.; 3]);
        assert_eq!(platform_motion(None, Some(&lift(1.))), [0.; 3]);
        assert_eq!(platform_motion(Some(&lift(1.)), None), [0.; 3]);
    }
}

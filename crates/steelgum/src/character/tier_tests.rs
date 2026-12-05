//! Speed tiers limited to directions and locked by sources.

use std::collections::BTreeSet;

use super::motor_tests::{OPEN, TICK, forward, steps};
use super::profile_tests::example;
use super::*;

/// The example's sprint held with movement `[right, forward]`.
fn sprint(movement: [f32; 2]) -> Intent {
    Intent {
        movement,
        tier: Some("sprint".to_owned()),
        ..forward()
    }
}

/// The tier and speed after a tick from rest with `intent`.
fn tier_after(intent: &Intent) -> (String, f32) {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.step(&profile, intent, &OPEN, TICK);
    (motor.tier().to_owned(), motor.speed())
}

#[test]
fn a_forward_tier_applies_ahead_and_on_forward_diagonals_only() {
    // The example's sprint applies within 60 degrees of the facing.
    for (movement, tier, speed) in [
        ([0., 1.], "sprint", 7.425),
        ([1., 1.], "sprint", 7.425),
        ([-1., 1.], "sprint", 7.425),
        ([1., 0.], "walk", 4.5),
        ([-1., 0.], "walk", 4.5),
        ([0., -1.], "walk", 4.5),
        ([1., -1.], "walk", 4.5),
    ] {
        let (chosen, moved) = tier_after(&sprint(movement));
        assert_eq!(chosen, tier, "{movement:?}");
        assert!((moved - speed).abs() < 1e-3, "{movement:?}: {moved}");
    }
}

#[test]
fn turning_a_sprint_into_a_strafe_drops_to_the_base_tier_and_back() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    steps(&mut motor, &profile, &sprint([0., 1.]), &OPEN, 10);
    assert_eq!(motor.tier(), "sprint");
    let drained = motor.stamina(&profile).expect("a pool");
    steps(&mut motor, &profile, &sprint([1., 0.]), &OPEN, 10);
    assert_eq!(motor.tier(), "walk");
    assert!(
        motor.stamina(&profile).expect("a pool") >= drained,
        "a strafe with sprint held does not drain"
    );
    steps(&mut motor, &profile, &sprint([0., 1.]), &OPEN, 1);
    assert_eq!(motor.tier(), "sprint");
}

#[test]
fn a_lock_stops_a_sprint_under_way_until_it_is_released() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    steps(&mut motor, &profile, &sprint([0., 1.]), &OPEN, 5);
    assert_eq!(motor.tier(), "sprint");
    let locked = Intent {
        locked_tiers: BTreeSet::from(["sprint".to_owned()]),
        ..sprint([0., 1.])
    };
    motor.step(&profile, &locked, &OPEN, TICK);
    assert_eq!(motor.tier(), "walk");
    assert!((motor.speed() - 4.5).abs() < 1e-3);
    motor.step(&profile, &sprint([0., 1.]), &OPEN, TICK);
    assert_eq!(motor.tier(), "sprint");
}

#[test]
fn overlapping_lock_sources_keep_the_tier_locked_until_both_release() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let mut locks = TierLocks::default();
    locks.lock("sprint", "aim");
    locks.lock("sprint", "carry");
    let intent = |locks: &TierLocks| Intent {
        locked_tiers: locks.tiers().map(str::to_owned).collect(),
        ..sprint([0., 1.])
    };
    motor.step(&profile, &intent(&locks), &OPEN, TICK);
    assert_eq!(motor.tier(), "walk");
    locks.unlock("sprint", "aim");
    motor.step(&profile, &intent(&locks), &OPEN, TICK);
    assert_eq!(motor.tier(), "walk", "the carry still locks it");
    locks.unlock("sprint", "carry");
    motor.step(&profile, &intent(&locks), &OPEN, TICK);
    assert_eq!(motor.tier(), "sprint");
}

#[test]
fn locking_the_base_tier_changes_nothing() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let intent = Intent {
        locked_tiers: BTreeSet::from(["walk".to_owned()]),
        ..forward()
    };
    motor.step(&profile, &intent, &OPEN, TICK);
    assert_eq!(motor.tier(), "walk");
    assert!((motor.speed() - 4.5).abs() < 1e-3);
}

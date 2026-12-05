//! Timed stamina drains held by input actions.

use std::collections::BTreeSet;

use super::motor_tests::{OPEN, TICK, forward, steps};
use super::profile_tests::example;
use super::*;

fn breath() -> Intent {
    Intent {
        drains: BTreeSet::from(["breath".to_owned()]),
        look_scale: 1.,
        ..Intent::default()
    }
}

fn started() -> MotorEvent {
    MotorEvent::DrainStarted {
        drain: "breath".to_owned(),
    }
}

fn stopped() -> MotorEvent {
    MotorEvent::DrainStopped {
        drain: "breath".to_owned(),
    }
}

#[test]
fn a_held_drain_spends_stamina_and_stops_at_its_time_limit() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    // The example's breath spends 13.333 a second for at most 3 seconds:
    // 180 ticks at 60 Hz.
    let events = steps(&mut motor, &profile, &breath(), &OPEN, 180);
    assert_eq!(events, [started()]);
    assert_eq!(motor.draining().collect::<Vec<_>>(), ["breath"]);
    let left = motor.stamina(&profile).expect("a pool");
    assert!((left - 60.).abs() < 0.01, "{left}");
    let events = motor.step(&profile, &breath(), &OPEN, TICK);
    assert_eq!(events, [stopped()]);
    assert_eq!(motor.draining().count(), 0);
    // Still held, a spent drain neither runs nor lets stamina recover past
    // the delay any slower than standing still.
    steps(&mut motor, &profile, &breath(), &OPEN, 120);
    assert!(motor.stamina(&profile).expect("a pool") > left);
    assert_eq!(motor.draining().count(), 0);
    // Released and held again, it runs again.
    motor.step(&profile, &Intent::default(), &OPEN, TICK);
    let events = motor.step(&profile, &breath(), &OPEN, TICK);
    assert_eq!(events, [started()]);
}

#[test]
fn releasing_a_drain_stops_it_and_recovery_waits_out_the_delay() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    steps(&mut motor, &profile, &breath(), &OPEN, 30);
    let left = motor.stamina(&profile).expect("a pool");
    let events = motor.step(&profile, &Intent::default(), &OPEN, TICK);
    assert_eq!(events, [stopped()]);
    // The 0.6 s recovery delay: 36 ticks.
    steps(&mut motor, &profile, &Intent::default(), &OPEN, 35);
    assert_eq!(motor.stamina(&profile), Some(left));
    steps(&mut motor, &profile, &Intent::default(), &OPEN, 2);
    assert!(motor.stamina(&profile).expect("a pool") > left);
}

#[test]
fn a_drain_runs_dry_and_cannot_start_while_exhausted() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let both = Intent {
        tier: Some("sprint".to_owned()),
        movement: forward().movement,
        ..breath()
    };
    // Sprinting at 33.333 and the breath at 13.333 a second empty the
    // pool of 100 in about 2.14 seconds, before the breath's limit.
    let events = steps(&mut motor, &profile, &both, &OPEN, 129);
    assert_eq!(events, [started(), MotorEvent::Exhausted]);
    let events = motor.step(&profile, &both, &OPEN, TICK);
    assert_eq!(events, [stopped()]);
    assert_eq!(motor.tier(), "walk");
    // Released and held again while exhausted, it does not start.
    motor.step(&profile, &Intent::default(), &OPEN, TICK);
    let events = steps(&mut motor, &profile, &breath(), &OPEN, 10);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(motor.draining().count(), 0);
}

#[test]
fn a_drain_the_profile_lacks_is_ignored() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let unknown = Intent {
        drains: BTreeSet::from(["focus".to_owned()]),
        ..Intent::default()
    };
    let events = steps(&mut motor, &profile, &unknown, &OPEN, 10);
    assert!(events.is_empty());
    assert_eq!(motor.stamina(&profile), Some(100.));
}

//! Suspending a character, as while it sits in a vehicle, and resuming it.

use std::collections::BTreeSet;

use super::motor_tests::{OPEN, TICK, forward, steps};
use super::profile_tests::example;
use super::*;

#[test]
fn a_suspended_character_keeps_its_look_stance_and_stamina() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 30.);
    let sprint = Intent {
        tier: Some("sprint".to_owned()),
        look_degrees: [15., 10.],
        ..forward()
    };
    steps(&mut motor, &profile, &sprint, &OPEN, 60);
    let crouch = Intent {
        toggle_stance: Some("crouch".to_owned()),
        ..Intent::default()
    };
    motor.step(&profile, &crouch, &OPEN, TICK);
    let (yaw, pitch) = (motor.yaw_degrees(), motor.pitch_degrees());
    let left = motor.stamina(&profile).expect("a pool");
    assert!(left < 70., "{left}");

    assert!(motor.suspend().is_empty());
    assert_eq!(motor.phase(), MotionPhase::Suspended);
    // Suspended, intents do nothing: no movement, turning, jumps or drains.
    let busy = Intent {
        jump: true,
        drains: BTreeSet::from(["breath".to_owned()]),
        look_pixels: [100., 40.],
        ..sprint
    };
    let feet = motor.feet();
    let events = steps(&mut motor, &profile, &busy, &OPEN, 20);
    assert!(events.is_empty(), "{events:?}");
    assert_eq!(motor.feet(), feet);
    assert_eq!((motor.yaw_degrees(), motor.pitch_degrees()), (yaw, pitch));
    // Stamina waits out its delay and then recovers as at rest.
    assert_eq!(motor.stamina(&profile), Some(left), "within the delay");
    steps(&mut motor, &profile, &busy, &OPEN, 30);
    let rested = motor.stamina(&profile).expect("a pool");
    assert!(rested > left, "{rested}");
    // A capture shot placing it keeps it suspended.
    motor.place([1., 0., 1.], yaw, pitch);
    assert!(motor.suspended());

    motor.resume([5., 0., -2.]);
    assert_eq!(motor.phase(), MotionPhase::Grounded);
    assert_eq!(motor.feet(), [5., 0., -2.]);
    assert_eq!((motor.yaw_degrees(), motor.pitch_degrees()), (yaw, pitch));
    assert_eq!(motor.stance(), "crouch");
    assert_eq!(motor.stamina(&profile), Some(rested));
    motor.step(&profile, &forward(), &OPEN, TICK);
    assert!(
        (motor.speed() - 2.34).abs() < 1e-3,
        "it walks crouched again"
    );
}

#[test]
fn suspending_stops_a_running_drain() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let breath = Intent {
        drains: BTreeSet::from(["breath".to_owned()]),
        ..Intent::default()
    };
    steps(&mut motor, &profile, &breath, &OPEN, 5);
    assert_eq!(
        motor.suspend(),
        [MotorEvent::DrainStopped {
            drain: "breath".to_owned()
        }]
    );
    assert_eq!(motor.draining().count(), 0);
}

#[test]
fn a_suspended_motor_survives_a_snapshot() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.suspend();
    let text = serde_json::to_string(&motor).expect("the state serialises");
    let restored: CharacterMotor = serde_json::from_str(&text).expect("the state deserialises");
    assert_eq!(restored, motor);
    assert!(restored.suspended());
}

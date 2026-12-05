//! Putting a placed character straight into a stance, as a capture shot
//! does, with the same fit check as a toggled stance.

use super::motor_tests::{Flat, OPEN, TICK, forward, steps};
use super::profile_tests::example;
use super::*;

#[test]
fn a_placed_character_takes_each_stance_with_its_eye_and_shape() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    for stance in &profile.stances {
        let before = motor.stance().to_owned();
        motor.place([2., 0., 3.], 90., 0.);
        let changed = motor
            .set_stance(&profile, &stance.id, &OPEN)
            .expect("the stance fits in the open");
        let expected = (before != stance.id).then(|| MotorEvent::StanceChanged {
            stance: stance.id.clone(),
        });
        assert_eq!(changed, expected, "{}", stance.id);
        assert_eq!(motor.stance(), stance.id);
        assert!((motor.eye(&profile)[1] - stance.eye_height).abs() < 1e-6);
        assert_eq!(motor.shape(&profile), stance.shape);
        assert_eq!(motor.body(&profile).shape, stance.shape);
    }
    // Setting the stance it is in changes nothing.
    let last = motor.stance().to_owned();
    assert_eq!(motor.set_stance(&profile, &last, &OPEN), Ok(None));
}

#[test]
fn a_stance_that_does_not_fit_is_refused_and_the_stance_kept() {
    let profile = example();
    let low = Flat {
        ceiling: Some(1.5),
        gap: 0.,
    };
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor
        .set_stance(&profile, "crouch", &low)
        .expect("crouching fits under 1.5 m");
    assert_eq!(
        motor.set_stance(&profile, "stand", &low),
        Err(StanceError::Blocked {
            stance: "stand".to_owned()
        })
    );
    assert_eq!(motor.stance(), "crouch");
    assert!((motor.eye(&profile)[1] - 1.24).abs() < 1e-6);
}

#[test]
fn an_unknown_stance_is_refused_with_the_profile_stances() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let error = motor
        .set_stance(&profile, "kneel", &OPEN)
        .expect_err("kneel is not a stance");
    assert_eq!(
        error.to_string(),
        "stance \"kneel\" is not one of the character profile's stances: stand, crouch, prone"
    );
    assert_eq!(motor.stance(), "stand");
}

#[test]
fn only_a_grounded_character_changes_stance() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.suspend();
    assert!(matches!(
        motor.set_stance(&profile, "crouch", &OPEN),
        Err(StanceError::NotGrounded { .. })
    ));
    motor.resume([0.; 3]);
    let jump = Intent {
        jump: true,
        ..forward()
    };
    steps(&mut motor, &profile, &jump, &OPEN, 2);
    assert_eq!(motor.phase(), MotionPhase::Airborne);
    let error = motor
        .set_stance(&profile, "crouch", &OPEN)
        .expect_err("airborne");
    assert_eq!(
        error.to_string(),
        "the character changes stance only on the ground; it is airborne, so it keeps stance \"stand\""
    );
    // Placing it again grounds it, so the stance applies.
    motor.place([0.; 3], 0., 0.);
    motor
        .set_stance(&profile, "prone", &OPEN)
        .expect("placed on the ground");
    motor.step(&profile, &Intent::default(), &OPEN, TICK);
    assert_eq!(motor.stance(), "prone");
}

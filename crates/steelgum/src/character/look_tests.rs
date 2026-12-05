//! Free look, the view angles cameras read, and the velocity a walk cycle
//! follows.

use super::motor_tests::{OPEN, TICK, forward, steps};
use super::profile_tests::example;
use super::*;

/// The example's free look turns the head up to 80.21 degrees either way
/// and 37.24 up or down, and eases back at 17 per second.
fn glance(degrees: [f32; 2]) -> Intent {
    Intent {
        look_degrees: degrees,
        look_scale: 1.,
        free_look: true,
        ..Intent::default()
    }
}

#[test]
fn held_free_look_turns_only_the_head_within_its_limits() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 30.);
    motor.step(&profile, &glance([50., -10.]), &OPEN, TICK);
    assert_eq!([motor.yaw_degrees(), motor.pitch_degrees()], [30., 0.]);
    assert_eq!(motor.head_degrees(), [50., -10.]);
    assert_eq!(motor.view_angles(), [80., -10.]);

    motor.step(&profile, &glance([500., -500.]), &OPEN, TICK);
    assert_eq!(motor.head_degrees(), [80.21, -37.24]);
    assert_eq!(motor.yaw_degrees(), 30., "the body keeps its facing");
}

#[test]
fn the_head_keeps_the_view_within_the_look_pitch() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let up = Intent {
        look_degrees: [0., 80.],
        look_scale: 1.,
        ..Intent::default()
    };
    motor.step(&profile, &up, &OPEN, TICK);
    motor.step(&profile, &glance([0., 30.]), &OPEN, TICK);
    let [_, pitch] = motor.view_angles();
    assert!((pitch - 88.85).abs() < 1e-4, "{pitch}");
}

#[test]
fn a_released_head_eases_back_while_the_body_turns() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.step(&profile, &glance([60., 0.]), &OPEN, TICK);
    let turn = Intent {
        look_degrees: [10., 0.],
        look_scale: 1.,
        ..Intent::default()
    };
    motor.step(&profile, &turn, &OPEN, TICK);
    assert_eq!(motor.yaw_degrees(), 10.);
    let kept = (-17f32 * TICK).exp();
    assert!((motor.head_degrees()[0] - 60. * kept).abs() < 1e-4);
    steps(&mut motor, &profile, &Intent::default(), &OPEN, 60);
    assert!(
        motor.head_degrees()[0].abs() < 0.01,
        "{:?}",
        motor.head_degrees()
    );
}

#[test]
fn without_free_look_the_action_turns_the_body() {
    let mut profile = example();
    if let Look::Free { free_look, .. } = &mut profile.look {
        *free_look = FreeLook::None;
    }
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.step(&profile, &glance([20., 0.]), &OPEN, TICK);
    assert_eq!(motor.yaw_degrees(), 20.);
    assert_eq!(motor.head_degrees(), [0.; 2]);
}

#[test]
fn placing_the_character_faces_the_head_ahead() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.step(&profile, &glance([40., 0.]), &OPEN, TICK);
    motor.place([1., 0., 1.], 90., 0.);
    assert_eq!(motor.head_degrees(), [0.; 2]);
    assert_eq!(motor.view_angles(), [90., 0.]);
}

#[test]
fn velocity_follows_the_body_and_leaves_out_the_platform() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 90.);
    steps(&mut motor, &profile, &forward(), &OPEN, 120);
    let [x, y, z] = motor.velocity();
    // Facing 90 degrees walks towards -X at the walk speed.
    assert!(
        x < -1. && z.abs() < 1e-4 && y.abs() < 1e-4,
        "{:?}",
        motor.velocity()
    );
    assert!((motor.speed() - x.abs()).abs() < 1e-4);

    let carried = Intent {
        carry: [0., 0.02, 0.],
        ..Intent::default()
    };
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.step(&profile, &carried, &OPEN, TICK);
    assert_eq!(motor.velocity(), [0.; 3], "riding a lift is standing still");
}

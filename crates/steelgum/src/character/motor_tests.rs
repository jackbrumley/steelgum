//! The motor's state machine on an endless flat floor, optionally under a
//! ceiling. Collisions with scene objects, steps, climbs and vaults are
//! tested against real colliders in `steelgum-physics`.

use super::profile_tests::example;
use super::*;

pub(super) const TICK: f32 = 1. / 60.;

/// An endless floor at height zero that rests a body `gap` above it, as a
/// collision solver's contact offset does, and an optional ceiling.
pub(super) struct Flat {
    pub(super) ceiling: Option<f32>,
    pub(super) gap: f32,
}

impl Flat {
    fn top_fits(&self, body: Body) -> bool {
        self.ceiling
            .is_none_or(|ceiling| body.feet[1] + body.shape.height() <= ceiling + 0.0001)
    }
}

impl CharacterWorld for Flat {
    fn move_body(&self, body: Body, desired: [f32; 3], _: MoveLimits, _: f32) -> BodyMove {
        let mut feet: [f32; 3] = std::array::from_fn(|axis| body.feet[axis] + desired[axis]);
        let grounded = feet[1] <= self.gap;
        feet[1] = feet[1].max(self.gap);
        if let Some(ceiling) = self.ceiling {
            feet[1] = feet[1].min(ceiling - body.shape.height());
        }
        BodyMove {
            feet,
            grounded,
            ground: grounded.then(|| GroundContact {
                id: "floor".to_owned(),
                gap: feet[1],
            }),
            touched: Vec::new(),
        }
    }

    fn body_fits(&self, body: Body) -> bool {
        self.top_fits(body)
    }

    fn cast_body(&self, _: Body, _: [f32; 3], _: f32) -> Option<f32> {
        None
    }

    fn cast_ray(&self, origin: [f32; 3], direction: [f32; 3], max_distance: f32) -> Option<f32> {
        (direction[1] < 0.)
            .then(|| origin[1] / -direction[1])
            .filter(|distance| (0. ..=max_distance).contains(distance))
    }
}

pub(super) const OPEN: Flat = Flat {
    ceiling: None,
    gap: 0.,
};

pub(super) fn forward() -> Intent {
    Intent {
        movement: [0., 1.],
        look_scale: 1.,
        ..Intent::default()
    }
}

pub(super) fn steps(
    motor: &mut CharacterMotor,
    profile: &CharacterProfile,
    intent: &Intent,
    world: &Flat,
    ticks: usize,
) -> Vec<MotorEvent> {
    (0..ticks)
        .flat_map(|_| motor.step(profile, intent, world, TICK))
        .collect()
}

#[test]
fn walking_follows_the_facing_at_the_stance_speed() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 90.);
    steps(&mut motor, &profile, &forward(), &OPEN, 60);
    let [x, y, z] = motor.feet();
    assert!((x + 4.5).abs() < 1e-3, "{x}");
    assert!(z.abs() < 1e-4 && y == 0.);
    assert!((motor.speed() - 4.5).abs() < 1e-3);
    assert_eq!(motor.phase(), MotionPhase::Grounded);

    // Diagonal input is no faster than straight input.
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let diagonal = Intent {
        movement: [1., 1.],
        ..forward()
    };
    motor.step(&profile, &diagonal, &OPEN, TICK);
    assert!((motor.speed() - 4.5).abs() < 1e-3);
}

#[test]
fn a_jump_rises_lands_and_does_not_repeat() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let jump = Intent {
        jump: true,
        ..Intent::default()
    };
    let events = motor.step(&profile, &jump, &OPEN, TICK);
    assert_eq!(events, [MotorEvent::Jumped]);
    assert_eq!(motor.phase(), MotionPhase::Airborne);
    let mut peak = 0_f32;
    let mut landed = None;
    for tick in 1..100 {
        let events = motor.step(&profile, &Intent::default(), &OPEN, TICK);
        peak = peak.max(motor.feet()[1]);
        if events.contains(&MotorEvent::Landed) {
            landed = Some(tick);
            break;
        }
    }
    // Speed 5 against gravity 15 peaks near 5² / 30 metres.
    assert!((0.78..0.84).contains(&peak), "{peak}");
    // About 2 × 5 / 15 seconds in the air.
    assert_eq!(landed, Some(38));
    assert!(motor.grounded());
    assert_eq!(motor.feet()[1], 0.);
    // The jump's cost waits out its recovery delay, then recovers.
    assert!(motor.stamina(&profile).is_some_and(|left| left < 100.));
}

#[test]
fn sprinting_drains_stamina_until_exhausted_then_walks_until_recovered() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let sprint = Intent {
        tier: Some("sprint".to_owned()),
        ..forward()
    };
    motor.step(&profile, &sprint, &OPEN, TICK);
    assert_eq!(motor.tier(), "sprint");
    assert!((motor.speed() - 7.425).abs() < 1e-3);
    // 100 stamina at 33.333 a second lasts three seconds.
    let events = steps(&mut motor, &profile, &sprint, &OPEN, 181);
    assert_eq!(events, [MotorEvent::Exhausted]);
    assert!(motor.exhausted());
    motor.step(&profile, &sprint, &OPEN, TICK);
    assert_eq!(motor.tier(), "walk");
    assert!((motor.speed() - 4.5).abs() < 1e-3);
    // Standing still recovers 13.333 a second after the 0.6 s delay, and
    // sprinting unlocks at 33.333: about 36 + 150 ticks.
    let recovered = (1..400)
        .find(|_| {
            motor.step(&profile, &Intent::default(), &OPEN, TICK);
            !motor.exhausted()
        })
        .expect("stamina recovers");
    assert!((184..=188).contains(&recovered), "{recovered}");
    motor.step(&profile, &sprint, &OPEN, TICK);
    assert_eq!(motor.tier(), "sprint");
}

#[test]
fn a_stance_without_a_tier_moves_at_the_base_tier() {
    let profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let crouch = Intent {
        toggle_stance: Some("crouch".to_owned()),
        ..Intent::default()
    };
    let events = motor.step(&profile, &crouch, &OPEN, TICK);
    assert_eq!(
        events,
        [MotorEvent::StanceChanged {
            stance: "crouch".to_owned()
        }]
    );
    let sprint = Intent {
        tier: Some("sprint".to_owned()),
        ..forward()
    };
    motor.step(&profile, &sprint, &OPEN, TICK);
    assert_eq!(motor.tier(), "walk");
    assert!((motor.speed() - 2.34).abs() < 1e-3);
    assert_eq!(motor.stamina(&profile), Some(100.));
    assert!((motor.eye(&profile)[1] - 1.24).abs() < 1e-6);
}

#[test]
fn a_ceiling_blocks_standing_up_and_cuts_a_jump_short() {
    let profile = example();
    let low = Flat {
        ceiling: Some(1.5),
        gap: 0.,
    };
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let toggle = |stance: &str| Intent {
        toggle_stance: Some(stance.to_owned()),
        ..Intent::default()
    };
    motor.step(&profile, &toggle("crouch"), &low, TICK);
    assert_eq!(motor.stance(), "crouch");
    // Toggling crouch again returns to the start stance, which does not fit.
    let events = motor.step(&profile, &toggle("crouch"), &low, TICK);
    assert_eq!(
        events,
        [MotorEvent::StanceBlocked {
            stance: "stand".to_owned()
        }]
    );
    assert_eq!(motor.stance(), "crouch");
    motor.step(&profile, &toggle("prone"), &low, TICK);
    assert_eq!(motor.stance(), "prone");
    assert_eq!(motor.shape(&profile).height(), 0.43);

    // A standing jump under a 2.2 m ceiling stops rising when the head
    // reaches it.
    let roof = Flat {
        ceiling: Some(2.2),
        gap: 0.,
    };
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let jump = Intent {
        jump: true,
        ..Intent::default()
    };
    motor.step(&profile, &jump, &roof, TICK);
    let peak = (0..60)
        .map(|_| {
            motor.step(&profile, &Intent::default(), &roof, TICK);
            motor.feet()[1]
        })
        .fold(0_f32, f32::max);
    assert!((peak - (2.2 - 1.78)).abs() < 1e-4, "{peak}");
}

#[test]
fn free_look_turns_and_clamps_and_fixed_look_keeps_the_facing() {
    let mut profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let look = Intent {
        look_pixels: [-100., 0.],
        look_degrees: [0., 5.],
        look_scale: 0.5,
        ..Intent::default()
    };
    motor.step(&profile, &look, &OPEN, TICK);
    assert!((motor.yaw_degrees() - 7.16).abs() < 1e-4);
    assert!((motor.pitch_degrees() - 5.).abs() < 1e-4);
    let up = Intent {
        look_degrees: [-20., 500.],
        ..look
    };
    motor.step(&profile, &up, &OPEN, TICK);
    assert_eq!(motor.pitch_degrees(), 88.85);
    assert!((0. ..360.).contains(&motor.yaw_degrees()));

    profile.look = Look::Fixed;
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    motor.step(&profile, &up, &OPEN, TICK);
    assert_eq!([motor.yaw_degrees(), motor.pitch_degrees()], [0., 0.]);
}

#[test]
fn the_same_inputs_give_the_same_motion() {
    let profile = example();
    let script: Vec<Intent> = (0..240)
        .map(|tick| Intent {
            movement: [((tick / 30) % 3) as f32 - 1., 1.],
            look_pixels: [(tick % 7) as f32, 0.],
            look_scale: 1.,
            jump: tick % 50 == 0,
            tier: (tick % 90 < 45).then(|| "sprint".to_owned()),
            ..Intent::default()
        })
        .collect();
    let run = || {
        let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
        for intent in &script {
            motor.step(&profile, intent, &OPEN, TICK);
        }
        motor
    };
    assert_eq!(run(), run());
}

#[test]
fn a_reloaded_profile_without_the_stance_returns_to_its_start_stance() {
    let mut profile = example();
    let mut motor = CharacterMotor::new(&profile, [0.; 3], 0.);
    let prone = Intent {
        toggle_stance: Some("prone".to_owned()),
        ..Intent::default()
    };
    motor.step(&profile, &prone, &OPEN, TICK);
    assert_eq!(motor.stance(), "prone");
    profile.stances.retain(|stance| stance.id != "prone");
    profile.controls.stances.remove("prone");
    profile.stamina = StaminaModel::None;
    motor.refit(&profile);
    assert_eq!(motor.stance(), "stand");
    assert_eq!(motor.stamina(&profile), None);
}

#[test]
fn the_ground_point_is_the_feet_lowered_by_the_resting_gap() {
    let profile = example();
    // A solver that rests bodies 1.4 cm above the floor.
    let resting = Flat {
        ceiling: None,
        gap: 0.014,
    };
    let mut motor = CharacterMotor::new(&profile, [0., 0.5, 0.], 0.);
    assert_eq!(motor.ground_point(), motor.feet(), "not yet on the ground");
    steps(&mut motor, &profile, &Intent::default(), &resting, 30);
    assert!(motor.grounded());
    assert_eq!(motor.feet()[1], 0.014);
    assert_eq!(motor.ground_point(), [0., 0., 0.]);
    // Airborne, the ground point is the feet again.
    let jump = Intent {
        jump: true,
        ..Intent::default()
    };
    motor.step(&profile, &jump, &resting, TICK);
    assert_eq!(motor.ground_point(), motor.feet());
}

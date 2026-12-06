//! The character motor 4 km from the origin, where an `f32` position step
//! is about half a millimetre, behaves as it does at the origin.

use std::path::Path;

use steelgum::character::{
    CharacterMotor, CharacterProfile, Intent, MotionPhase, MotorEvent, POSITION_QUANTUM,
    parse_profile,
};

use super::*;

const TICK: f32 = 1. / 60.;
const FAR: f32 = 4000.;

fn profile() -> CharacterProfile {
    parse_profile(
        include_str!("../../../schemas/steelgum.character-profile/example.json"),
        Path::new("example.json"),
    )
    .expect("the example profile")
}

/// A floor, a raised step ahead, a low cover and a roof, all shifted by
/// `offset` along X and Z.
fn course(offset: f32) -> SceneColliders {
    let object = |id: &str, [x, y, z]: [f32; 3], size: [f32; 3]| {
        let center = [x + offset, y, z + offset];
        format!(
            r#"{{"id":"{id}","center":{center:?},"size":{size:?},"color":[1,1,1],"solid":true}}"#
        )
    };
    let objects = [
        object("floor", [0., -0.5, 0.], [60., 1., 60.]),
        // A 0.25 m raised floor from Z -1 to -11, in front of the start.
        object("step", [0., 0.125, -6.], [2., 0.25, 10.]),
        // A low cover over X 10, underside at 1.5 m.
        object("cover", [10., 1.6, 0.], [2., 0.2, 2.]),
        // A roof over X -10, underside at 2.2 m.
        object("roof", [-10., 2.3, 0.], [2., 0.2, 2.]),
    ];
    let json = format!(r#"{{"version":1,"objects":[{}]}}"#, objects.join(","));
    SceneColliders::new(&steelgum::scene_fixture::load(&json).expect("a valid course"))
}

/// What happened on the course, relative to the offset.
#[derive(Debug)]
struct Outcome {
    standing: (MotionPhase, Option<String>, f32, f32),
    stepped_up: f32,
    under_cover: Vec<MotorEvent>,
    jump_peak: f32,
    jump_events: Vec<MotorEvent>,
}

fn run(offset: f32) -> Outcome {
    let profile = profile();
    let colliders = course(offset);
    let world = CharacterQueries {
        colliders: &colliders,
        layer: CollisionLayer::Movement,
        filter: ColliderFilter::All,
    };
    let at = |x: f32, z: f32| [x + offset, 0., z + offset];
    let still = Intent {
        look_scale: 1.,
        ..Intent::default()
    };
    let step = |motor: &mut CharacterMotor, intent: &Intent, ticks: usize| {
        (0..ticks)
            .flat_map(|_| motor.step(&profile, intent, &world, TICK))
            .collect::<Vec<_>>()
    };

    // Standing still for a second.
    let mut motor = CharacterMotor::new(&profile, at(0., 0.), 0.);
    step(&mut motor, &still, 60);
    let standing = (
        motor.phase(),
        motor.ground().map(str::to_owned),
        motor.feet()[1],
        motor.speed() * TICK,
    );

    // Walking up the step.
    let forward = Intent {
        movement: [0., 1.],
        ..still.clone()
    };
    step(&mut motor, &forward, 60);
    let stepped_up = motor.feet()[1];

    // Crouching under the cover, then trying to stand.
    let mut motor = CharacterMotor::new(&profile, at(10., 0.), 0.);
    let crouch = Intent {
        toggle_stance: Some("crouch".to_owned()),
        ..still.clone()
    };
    let mut under_cover = step(&mut motor, &crouch, 1);
    under_cover.extend(step(&mut motor, &crouch, 1));

    // Jumping under the roof.
    let mut motor = CharacterMotor::new(&profile, at(-10., 0.), 0.);
    let jump = Intent {
        jump: true,
        ..still.clone()
    };
    let mut jump_events = step(&mut motor, &jump, 1);
    let mut jump_peak = 0_f32;
    for _ in 0..60 {
        jump_events.extend(step(&mut motor, &still, 1));
        jump_peak = jump_peak.max(motor.feet()[1]);
    }
    Outcome {
        standing,
        stepped_up,
        under_cover,
        jump_peak,
        jump_events,
    }
}

#[test]
fn four_kilometres_out_the_motor_stands_steps_and_meets_ceilings_as_at_the_origin() {
    let near = run(0.);
    let far = run(FAR);
    // The position step at 4 km is within the quantum the tolerances use.
    const { assert!((FAR + 1.) * f32::EPSILON <= POSITION_QUANTUM) };

    let (phase, ground, height, still) = &far.standing;
    assert_eq!(*phase, MotionPhase::Grounded);
    assert_eq!(ground.as_deref(), Some("floor"));
    assert_eq!((*phase, ground), (near.standing.0, &near.standing.1));
    assert!(
        (height - near.standing.2).abs() < 2. * POSITION_QUANTUM,
        "{far:?}"
    );
    assert!(
        *still <= 4. * POSITION_QUANTUM,
        "rounding read as walking: {far:?}"
    );

    assert!((near.stepped_up - 0.25).abs() < 0.02, "{near:?}");
    assert!(
        (far.stepped_up - near.stepped_up).abs() < 2. * POSITION_QUANTUM,
        "{far:?}"
    );

    assert_eq!(
        far.under_cover,
        [
            MotorEvent::StanceChanged {
                stance: "crouch".to_owned()
            },
            MotorEvent::StanceBlocked {
                stance: "stand".to_owned()
            }
        ]
    );
    assert_eq!(far.under_cover, near.under_cover);

    // The roof's underside at 2.2 m stops a 1.78 m body at 0.42 m.
    assert!((near.jump_peak - 0.42).abs() < 0.02, "{near:?}");
    assert!(
        (far.jump_peak - near.jump_peak).abs() < 2. * POSITION_QUANTUM,
        "{far:?}"
    );
    assert_eq!(far.jump_events, near.jump_events);
    assert!(far.jump_events.contains(&MotorEvent::Landed), "{far:?}");
}

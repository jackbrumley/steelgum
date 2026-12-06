//! `steelgum::character::CharacterMotor` moving through real scene
//! colliders: steps, climbs, vaults, ceilings, debris and determinism.

use std::path::Path;

use steelgum::character::{
    CharacterMotor, CharacterProfile, Intent, MotionPhase, MotorEvent, parse_profile,
};

use super::*;

const TICK: f32 = 1. / 60.;

fn profile() -> CharacterProfile {
    parse_profile(
        include_str!("../../../schemas/steelgum.character-profile/example.json"),
        Path::new("example.json"),
    )
    .expect("the example profile")
}

/// A floor and the given objects, each `(id, center, size)`.
fn scene(objects: &[(&str, [f32; 3], [f32; 3])]) -> SceneColliders {
    let objects: Vec<String> = objects
        .iter()
        .map(|(id, center, size)| {
            format!(
                r#",{{"id":"{id}","center":{center:?},"size":{size:?},"color":[1,1,1],"solid":true}}"#
            )
        })
        .collect();
    let json = format!(
        r#"{{"version":1,"objects":[
          {{"id":"floor","center":[0,-0.5,0],"size":[40,1,40],"color":[1,1,1],"solid":true}}{}
        ]}}"#,
        objects.concat()
    );
    SceneColliders::new(&steelgum::scene_fixture::load(&json).unwrap())
}

const COVER: (&str, [f32; 3], [f32; 3]) = ("cover", [0., 0.45, 0.], [2., 0.9, 0.5]);

fn queries(colliders: &SceneColliders) -> CharacterQueries<'_> {
    CharacterQueries {
        colliders,
        layer: CollisionLayer::Movement,
        filter: ColliderFilter::All,
    }
}

/// Step the motor, collecting every event.
fn run(
    motor: &mut CharacterMotor,
    profile: &CharacterProfile,
    colliders: &SceneColliders,
    intent: &Intent,
    ticks: usize,
) -> Vec<MotorEvent> {
    (0..ticks)
        .flat_map(|_| motor.step(profile, intent, &queries(colliders), TICK))
        .collect()
}

fn jump(movement: [f32; 2]) -> Intent {
    Intent {
        movement,
        jump: true,
        look_scale: 1.,
        ..Intent::default()
    }
}

fn hold(movement: [f32; 2]) -> Intent {
    Intent {
        movement,
        look_scale: 1.,
        ..Intent::default()
    }
}

#[test]
fn jumping_still_at_low_cover_climbs_onto_it() {
    let profile = profile();
    let colliders = scene(&[COVER]);
    // Facing -Z, 0.37 m from the cover's face.
    let mut motor = CharacterMotor::new(&profile, [0., 0., 0.9], 0.);
    let events = run(&mut motor, &profile, &colliders, &jump([0., 0.]), 1);
    assert_eq!(events, [MotorEvent::ClimbStarted]);
    assert_eq!(motor.phase(), MotionPhase::Climbing);
    // Ten, fifteen and nine ticks at 60 Hz after the tick that starts it.
    let events = run(&mut motor, &profile, &colliders, &hold([0., 0.]), 34);
    assert_eq!(events, [MotorEvent::TraversalFinished]);
    let [_, y, z] = motor.feet();
    assert!((y - 0.9).abs() < 0.01, "{:?}", motor.feet());
    // The body travelled 0.37 m to the face and 0.38 m past it.
    assert!((z - (0.9 - 0.37 - 0.38)).abs() < 0.01, "{z}");
    run(&mut motor, &profile, &colliders, &hold([0., 0.]), 5);
    assert!(motor.grounded());
    assert_eq!(motor.ground(), Some("cover"));
    // A climb costs stamina.
    assert!(motor.stamina(&profile).is_some_and(|left| left < 90.));
}

#[test]
fn low_headroom_turns_a_climb_into_a_jump() {
    let profile = profile();
    let colliders = scene(&[COVER, ("overhead", [0., 2.1, 0.15], [3., 0.2, 2.7])]);
    let mut motor = CharacterMotor::new(&profile, [0., 0., 0.9], 0.);
    let events = run(&mut motor, &profile, &colliders, &jump([0., 0.]), 1);
    assert_eq!(events, [MotorEvent::Jumped]);
    run(&mut motor, &profile, &colliders, &hold([0., 0.]), 70);
    assert!(motor.feet()[1].abs() < 0.02, "{:?}", motor.feet());
}

#[test]
fn jumping_forward_vaults_over_cover_onto_the_floor_beyond() {
    let profile = profile();
    let colliders = scene(&[COVER]);
    let mut motor = CharacterMotor::new(&profile, [0., 0., 0.9], 0.);
    let events = run(&mut motor, &profile, &colliders, &jump([0., 1.]), 1);
    assert_eq!(events, [MotorEvent::VaultStarted]);
    let events = run(&mut motor, &profile, &colliders, &hold([0., 0.]), 34);
    assert_eq!(events, [MotorEvent::TraversalFinished]);
    let [_, y, z] = motor.feet();
    assert!(y.abs() < 0.01, "{:?}", motor.feet());
    // Past the far face at -0.25 by 0.12 m, the body's back edge clear.
    assert!((z - (-0.25 - 0.12 - 0.28)).abs() < 0.05, "{z}");
}

#[test]
fn a_wall_too_deep_or_too_tall_is_jumped_at_instead() {
    let profile = profile();
    for wall in [
        ("deep", [0., 0.45, -1.5], [2., 0.9, 3.5]),
        ("tall", [0., 1.2, 0.], [2., 2.4, 0.5]),
    ] {
        let colliders = scene(&[wall]);
        let mut motor = CharacterMotor::new(&profile, [0., 0., 0.9], 0.);
        let events = run(&mut motor, &profile, &colliders, &jump([0., 1.]), 1);
        assert_eq!(events, [MotorEvent::Jumped], "{}", wall.0);
        let events = run(&mut motor, &profile, &colliders, &jump([0., 0.]), 1);
        assert!(events.is_empty(), "{}: no jump in the air", wall.0);
    }
}

#[test]
fn steps_within_the_step_height_are_walked_up_and_taller_ones_block() {
    let profile = profile();
    for (height, climbed) in [(0.25, true), (0.5, false)] {
        // A raised floor from Z -1 to -11.
        let colliders = scene(&[("step", [0., height / 2., -6.], [2., height, 10.])]);
        let mut motor = CharacterMotor::new(&profile, [0., 0., 0.], 0.);
        run(&mut motor, &profile, &colliders, &hold([0., 1.]), 60);
        let [_, y, z] = motor.feet();
        if climbed {
            assert!(
                (y - height).abs() < 0.02 && z < -1.,
                "{height}: {:?}",
                motor.feet()
            );
        } else {
            assert!(y.abs() < 0.02 && z > -1.05, "{height}: {:?}", motor.feet());
        }
    }
}

#[test]
fn a_crouch_fits_under_cover_and_cannot_stand_until_clear() {
    let profile = profile();
    // The overhead's underside is at 1.5 m.
    let colliders = scene(&[("overhead", [0., 1.6, 0.], [2., 0.2, 1.4])]);
    let mut motor = CharacterMotor::new(&profile, [0., 0., 2.], 0.);
    let crouch = Intent {
        toggle_stance: Some("crouch".to_owned()),
        ..hold([0., 0.])
    };
    run(&mut motor, &profile, &colliders, &crouch, 1);
    assert_eq!(motor.stance(), "crouch");
    // Walking in standing would stop at the overhead; crouched it goes under.
    run(&mut motor, &profile, &colliders, &hold([0., 1.]), 50);
    assert!(motor.feet()[2].abs() < 0.2, "{:?}", motor.feet());
    let events = run(&mut motor, &profile, &colliders, &crouch, 1);
    assert_eq!(
        events,
        [MotorEvent::StanceBlocked {
            stance: "stand".to_owned()
        }]
    );
    run(&mut motor, &profile, &colliders, &hold([0., 1.]), 30);
    run(&mut motor, &profile, &colliders, &crouch, 1);
    assert_eq!(motor.stance(), "stand");
}

#[test]
fn the_motor_stands_on_loose_debris() {
    let scene = steelgum::scene_fixture::load(
        r#"{"version": 4, "groups": [{"id": "heap", "name": "Heap", "members": ["plank"],
              "structure": {"density": 300, "glue": 1000}}],
            "objects": [
              {"id": "floor", "center": [0, -0.5, 0], "size": [40, 1, 40], "color": [1, 1, 1], "solid": true},
              {"id": "plank", "center": [0, 0.4, -2], "size": [2, 0.2, 1.2], "color": [1, 1, 1], "solid": true}
            ]}"#,
    )
    .unwrap();
    let mut colliders = SceneColliders::with_structures(&scene);
    for _ in 0..240 {
        colliders.step();
    }
    let profile = profile();
    let mut motor = CharacterMotor::new(&profile, [0., 0., 0.], 0.);
    let mut stood_on = None;
    for _ in 0..30 {
        run(&mut motor, &profile, &colliders, &hold([0., 0.6]), 1);
        stood_on = stood_on.or(motor
            .ground()
            .filter(|id| *id == "plank")
            .map(str::to_owned));
    }
    assert_eq!(stood_on.as_deref(), Some("plank"));
}

#[test]
fn the_same_script_moves_the_same_way_through_colliders() {
    let profile = profile();
    let colliders = scene(&[
        COVER,
        ("step", [3., 0.1, -2.], [2., 0.2, 2.]),
        ("wall", [0., 1., -6.], [10., 2., 0.5]),
    ]);
    let script: Vec<Intent> = (0..300)
        .map(|tick| Intent {
            movement: [((tick / 40) % 3) as f32 - 1., 1.],
            look_pixels: [((tick % 11) as f32) - 5., 0.],
            look_scale: 1.,
            jump: tick % 45 == 0,
            tier: (tick % 100 < 60).then(|| "sprint".to_owned()),
            ..Intent::default()
        })
        .collect();
    let play = || {
        let mut motor = CharacterMotor::new(&profile, [0., 0., 3.], 0.);
        let mut events = Vec::new();
        for intent in &script {
            events.extend(motor.step(&profile, intent, &queries(&colliders), TICK));
        }
        (motor, events)
    };
    let (first, events) = play();
    assert_eq!((first.clone(), events.clone()), play());
    assert!(events.contains(&MotorEvent::Jumped), "{events:?}");
}

/// What a networked game relies on: intents and motor state survive a
/// round trip through serialisation exactly, and a motor restored from a
/// mid-run snapshot ends bit-identical to one that ran straight through.
#[test]
fn a_restored_snapshot_replays_to_the_same_bits() {
    let profile = profile();
    let colliders = scene(&[
        COVER,
        ("step", [3., 0.1, -2.], [2., 0.2, 2.]),
        ("wall", [0., 1., -6.], [10., 2., 0.5]),
    ]);
    let script: Vec<Intent> = (0..240)
        .map(|tick| Intent {
            movement: [
                ((tick / 40) % 3) as f32 - 1.,
                if tick % 70 < 50 { 1. } else { 0. },
            ],
            look_pixels: [((tick % 9) as f32) - 4.5, ((tick % 5) as f32) - 2.],
            look_scale: 0.75,
            jump: tick % 37 == 0,
            tier: (tick % 100 < 60).then(|| "sprint".to_owned()),
            toggle_stance: (tick == 150).then(|| "crouch".to_owned()),
            ..Intent::default()
        })
        .map(|intent| {
            // Every intent goes over the wire and back first.
            let text = serde_json::to_string(&intent).expect("an intent serialises");
            serde_json::from_str(&text).expect("an intent deserialises")
        })
        .collect();
    let step = |motor: &mut CharacterMotor, intents: &[Intent]| {
        for intent in intents {
            motor.step(&profile, intent, &queries(&colliders), TICK);
        }
    };
    let mut straight = CharacterMotor::new(&profile, [0., 0., 3.], 0.);
    step(&mut straight, &script);

    let mut first_half = CharacterMotor::new(&profile, [0., 0., 3.], 0.);
    step(&mut first_half, &script[..117]);
    let snapshot = serde_json::to_string(&first_half).expect("the state serialises");
    let mut restored: CharacterMotor =
        serde_json::from_str(&snapshot).expect("the state deserialises");
    assert_eq!(restored, first_half);
    step(&mut restored, &script[117..]);

    let bits = |motor: &CharacterMotor| {
        let [x, y, z] = motor.feet();
        [
            x,
            y,
            z,
            motor.yaw_degrees(),
            motor.pitch_degrees(),
            motor.speed(),
        ]
        .map(f32::to_bits)
    };
    assert_eq!(bits(&restored), bits(&straight));
    assert_eq!(restored, straight);
    assert_eq!(
        serde_json::to_string(&restored).expect("serialises"),
        serde_json::to_string(&straight).expect("serialises")
    );
}

/// The solver rests a body a little above the floor, so a body posed from
/// its feet floats; its ground point is on the floor itself.
#[test]
fn the_ground_point_rests_on_the_floor_and_on_a_step() {
    let profile = profile();
    let colliders = scene(&[("step", [0., 0.1, -3.], [2., 0.2, 2.])]);
    let mut motor = CharacterMotor::new(&profile, [0., 0.3, 0.], 0.);
    run(&mut motor, &profile, &colliders, &hold([0., 0.]), 40);
    assert!(motor.grounded());
    assert!(motor.feet()[1] > 0.005, "{:?}", motor.feet());
    assert!(
        motor.ground_point()[1].abs() < 1e-4,
        "{:?}",
        motor.ground_point()
    );
    // Walk onto the step, whose top is at 0.2 m.
    run(&mut motor, &profile, &colliders, &hold([0., 1.]), 40);
    assert_eq!(motor.ground(), Some("step"));
    assert!(
        (motor.ground_point()[1] - 0.2).abs() < 1e-3,
        "{:?}",
        motor.ground_point()
    );
}

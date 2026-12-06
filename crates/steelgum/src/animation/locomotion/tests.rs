//! The cycle from a character's movement, the blend between stances and
//! postures, and the profile's rules.

use std::path::Path;

use glam::Vec2;
use serde_json::{Value, json};

use super::*;
use crate::animation::figure::FigurePoint;
use crate::character::{
    Body, BodyMove, CharacterMotor, CharacterProfile, CharacterWorld, GroundContact, Intent,
    MoveLimits, parse_profile,
};
use crate::kinds::{KindContext, NamedFiles, engine_kind};

pub(crate) const TICK: f32 = 1. / 60.;
const EXAMPLE: &str =
    include_str!("../../../../../schemas/steelgum.locomotion-profile/example.json");
const CHARACTER: &str =
    include_str!("../../../../../schemas/steelgum.character-profile/example.json");

/// The example locomotion profile, Groundsector's walk cycle as data.
pub(crate) fn example() -> LocomotionProfile {
    let value: Value = serde_json::from_str(EXAMPLE).expect("the example parses");
    crate::kinds::load(value, &context()).expect("the example profile is valid")
}

fn context() -> KindContext<'static> {
    KindContext {
        root: Path::new("."),
        document: Path::new("locomotion.json"),
        named_files: NamedFiles::Skip,
    }
}

fn character() -> CharacterProfile {
    parse_profile(CHARACTER, Path::new("character.json")).expect("the character example is valid")
}

/// The JSON Pointers of every problem with the example after `edit`.
fn problems(edit: impl FnOnce(&mut Value)) -> Vec<String> {
    let mut value: Value = serde_json::from_str(EXAMPLE).expect("the example parses");
    edit(&mut value);
    let kind = engine_kind::<LocomotionProfile>().expect("the kind is registered");
    match kind.load(value, &context()) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .problems
            .into_iter()
            .map(|problem| problem.pointer)
            .collect(),
    }
}

pub(crate) fn input(velocity: [f32; 3], stance: &str) -> LocomotionInput<'_> {
    LocomotionInput {
        velocity,
        yaw_degrees: 0.,
        stance,
        phase: MotionPhase::Grounded,
        head_degrees: [0.; 2],
        steady: false,
    }
}

/// An endless floor at height zero.
struct Floor;

impl CharacterWorld for Floor {
    fn move_body(&self, body: Body, desired: [f32; 3], _: MoveLimits, _: f32) -> BodyMove {
        let mut feet: [f32; 3] = std::array::from_fn(|axis| body.feet[axis] + desired[axis]);
        let grounded = feet[1] <= 0.;
        feet[1] = feet[1].max(0.);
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

    fn body_fits(&self, _: Body) -> bool {
        true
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

#[test]
fn the_example_profile_matches_the_character_example() {
    let profile = example();
    assert_eq!(profile.stances.len(), 3);
    assert!(matches!(profile.gait("prone"), Some(Gait::Crawl(_))));
    assert!(check_character(&profile, &character()).is_empty());
    let mut missing = profile.clone();
    missing.stances.retain(|gait| gait.stance != "crouch");
    missing.stances[0].stance = "walk".into();
    let found: Vec<String> = check_character(&missing, &character())
        .into_iter()
        .map(|problem| format!("{} {}", problem.pointer, problem.message))
        .collect();
    // "walk" is not a stance, and neither stand nor crouch has a gait.
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[0].starts_with("/stances/0/stance"));
}

#[test]
fn profile_rules_name_the_value_at_fault() {
    assert!(problems(|_| {}).is_empty());
    assert_eq!(
        problems(|value| value["stances"][1]["stance"] = json!("stand")),
        ["/stances/1/stance"]
    );
    assert_eq!(
        problems(|value| value["phases"][0]["posture"] = json!("dive")),
        ["/phases/0/posture"]
    );
    assert_eq!(
        problems(|value| value["phases"][0]["phase"] = json!("grounded")),
        ["/phases/0/phase"]
    );
    assert_eq!(
        problems(|value| value["stances"][0]["gait"]["cadence"] = json!([[1, 1], [0.5, 2]])),
        ["/stances/0/gait/cadence/1"]
    );
    assert_eq!(
        problems(|value| value["stances"][0]["gait"]["duty"] = json!([[0, 0.99]])),
        ["/stances/0/gait/duty"]
    );
    assert_eq!(
        problems(|value| value["figure"]["knee_left"] = json!([-0.11, 0.91, 0])),
        ["/figure"]
    );
}

/// The phase moves by the ground covered over the stride length, so a
/// planted foot keeps pace with the ground at any speed.
#[test]
fn the_cycle_covers_one_stride_length_of_ground_per_cycle() {
    let profile = example();
    for (speed, stance) in [
        (1.4, "stand"),
        (4.5, "stand"),
        (7.4, "stand"),
        (2.34, "crouch"),
    ] {
        let gait = profile.gait(stance).expect("the example has the stance");
        let mut cycle = Cycle::default();
        // Settle the easing, then measure a second of travel.
        for _ in 0..120 {
            cycle.advance(&profile, gait, Vec2::new(0., -speed), 0., TICK);
        }
        let start = cycle.phase();
        let length = cycle.stride_length(&profile, gait);
        for _ in 0..60 {
            cycle.advance(&profile, gait, Vec2::new(0., -speed), 0., TICK);
        }
        let cycles = (cycle.phase() - start).rem_euclid(1.) + (speed / length).floor();
        assert!(
            (cycles * length - speed).abs() < 0.01,
            "{speed} m/s: {cycles} cycles of {length} m"
        );
    }
}

/// The cycle reads the character motor: walking under the motor advances
/// the phase at the stand stride's cadence, heading straight on.
#[test]
fn the_motor_drives_the_cycle_from_its_velocity_and_stance() {
    let profile = example();
    let character = character();
    let mut motor = CharacterMotor::new(&character, [0.; 3], 90.);
    let forward = Intent {
        movement: [0., 1.],
        look_scale: 1.,
        ..Intent::default()
    };
    let mut locomotion = Locomotion::new();
    for _ in 0..120 {
        motor.step(&character, &forward, &Floor, TICK);
        locomotion
            .advance(&profile, &LocomotionInput::from_motor(&motor), TICK)
            .expect("the example has a stand gait");
    }
    let cycle = *locomotion.cycle();
    assert!((cycle.speed() - 4.5).abs() < 0.01, "{}", cycle.speed());
    // Facing -X and moving -X is straight ahead in the body's frame.
    assert!(cycle.heading().y < -0.999, "{:?}", cycle.heading());
    assert!(cycle.turn().abs() < 1e-3);
    let gait = profile.gait("stand").expect("stand");
    let expected = cycle.cadence(&profile, gait);
    let before = cycle.phase();
    motor.step(&character, &forward, &Floor, TICK);
    locomotion
        .advance(&profile, &LocomotionInput::from_motor(&motor), TICK)
        .expect("stand");
    let moved = (locomotion.cycle().phase() - before).rem_euclid(1.);
    assert!((moved - expected * TICK).abs() < 1e-4, "{moved}");
    assert_eq!(
        locomotion.source(),
        Some(&Source::Gait {
            stance: "stand".into()
        })
    );
}

#[test]
fn moving_sideways_turns_the_hips_and_backpedalling_keeps_them_square() {
    let profile = example();
    let gait = profile.gait("stand").expect("stand");
    let mut cycle = Cycle::default();
    for _ in 0..60 {
        cycle.advance(&profile, gait, Vec2::new(3., 0.), 0., TICK);
    }
    // Moving to the body's right turns the hips right, which is negative.
    assert!(cycle.heading().x > 0.99, "{:?}", cycle.heading());
    assert!(
        cycle.turn() < -0.5 && cycle.turn() >= -0.75,
        "{}",
        cycle.turn()
    );
    let mut cycle = Cycle::default();
    for _ in 0..120 {
        cycle.advance(&profile, gait, Vec2::new(0., 2.), 0., TICK);
    }
    assert!(cycle.backward() && cycle.turn().abs() < 0.01, "{cycle:?}");
    // Moving off backward into a side step keeps stepping backward.
    for _ in 0..60 {
        cycle.advance(&profile, gait, Vec2::new(2., 0.), 0., TICK);
    }
    assert!(cycle.backward());
}

#[test]
fn stopping_eases_the_speed_down() {
    let profile = example();
    let gait = profile.gait("stand").expect("stand");
    let mut cycle = Cycle::default();
    for _ in 0..60 {
        cycle.advance(&profile, gait, Vec2::new(0., -4.5), 0., TICK);
    }
    cycle.advance(&profile, gait, Vec2::ZERO, 0., TICK);
    assert!(cycle.speed() > 3.5);
    for _ in 0..60 {
        cycle.advance(&profile, gait, Vec2::ZERO, 0., TICK);
    }
    assert!(cycle.speed() < 0.01);
}

#[test]
fn a_steady_cycle_matches_the_distance_covered() {
    let profile = example();
    let gait = profile.gait("stand").expect("stand");
    let steady = Cycle::steady(&profile, gait, 10., 4.5, Vec2::NEG_Y);
    assert!((steady.speed() - 4.5).abs() < 1e-6);
    let expected = (10. / steady.stride_length(&profile, gait)).fract();
    assert!((steady.phase() - expected).abs() < 1e-5);
}

/// Crouching blends from the standing figure to the crouched one over the
/// profile's blend time, without a jump on the first frame.
#[test]
fn a_stance_change_blends_the_figure_over_the_blend_time() {
    let profile = example();
    let mut locomotion = Locomotion::new();
    let mut standing = rest_figure(&profile.figure);
    for _ in 0..30 {
        standing = locomotion
            .advance(&profile, &input([0.; 3], "stand"), TICK)
            .expect("stand");
    }
    let head = |figure: &Figure| figure[FigurePoint::Head].y;
    let first = locomotion
        .advance(&profile, &input([0.; 3], "crouch"), TICK)
        .expect("crouch");
    assert!(locomotion.blending());
    assert!((head(&first) - head(&standing)).abs() < 1e-5, "no jump");
    let mut heights = vec![head(&first)];
    let ticks = (profile.blend_seconds / TICK).round() as usize;
    for _ in 0..ticks {
        let figure = locomotion
            .advance(&profile, &input([0.; 3], "crouch"), TICK)
            .expect("crouch");
        heights.push(head(&figure));
    }
    assert!(!locomotion.blending());
    assert!(
        heights.windows(2).all(|pair| pair[1] <= pair[0] + 1e-6),
        "{heights:?}"
    );
    let crouched = *heights.last().expect("heights");
    assert!(head(&standing) - crouched > 0.4, "{crouched}");
    // Halfway through, the head is between the two.
    let middle = heights[ticks / 2];
    assert!(
        middle < head(&standing) - 0.1 && middle > crouched + 0.1,
        "{middle}"
    );
}

#[test]
fn a_jump_shows_its_posture_and_blends_back_on_landing() {
    let profile = example();
    let mut locomotion = Locomotion::new();
    locomotion
        .advance(&profile, &input([0.; 3], "stand"), TICK)
        .expect("stand");
    let mut airborne = input([0.; 3], "stand");
    airborne.phase = MotionPhase::Airborne;
    for _ in 0..30 {
        locomotion
            .advance(&profile, &airborne, TICK)
            .expect("stand");
    }
    assert_eq!(
        locomotion.source(),
        Some(&Source::Posture { id: "tuck".into() })
    );
    let tucked = locomotion
        .advance(&profile, &airborne, TICK)
        .expect("stand");
    let rest = rest_figure(&profile.figure);
    let lift = tucked[FigurePoint::AnkleLeft].y - rest[FigurePoint::AnkleLeft].y;
    assert!((lift - 0.21).abs() < 1e-4, "{lift}");
    locomotion
        .advance(&profile, &input([0.; 3], "stand"), TICK)
        .expect("stand");
    assert!(locomotion.blending());
}

#[test]
fn a_stance_without_a_gait_is_an_error_naming_it() {
    let profile = example();
    let error = Locomotion::new()
        .advance(&profile, &input([0.; 3], "swim"), TICK)
        .expect_err("swim has no gait");
    assert!(error.to_string().contains("\"swim\""), "{error}");
}

#[test]
fn turning_the_head_swings_the_head_point_round_the_neck() {
    let profile = example();
    let mut looking = input([0.; 3], "stand");
    let ahead = Locomotion::new()
        .advance(&profile, &looking, TICK)
        .expect("stand");
    looking.head_degrees = [90., 0.];
    let left = Locomotion::new()
        .advance(&profile, &looking, TICK)
        .expect("stand");
    let moved = left[FigurePoint::Head] - ahead[FigurePoint::Head];
    assert!(
        (moved.x + 0.09).abs() < 1e-5 && (moved.z - 0.09).abs() < 1e-5,
        "{moved}"
    );
}

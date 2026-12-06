//! Baked clips, and the cost of animating many characters.

use std::time::Instant;

use super::tests::{TICK, input};
use super::*;
use crate::animation::Skeleton;
use crate::animation::retarget::{Detail, RigSolver};
use crate::animation::test_rigs::{ENGINE, body, locomotion, map_for};

fn solver(profile: &LocomotionProfile) -> RigSolver {
    let skeleton = body(&ENGINE, &rest_figure(&profile.figure), 1.);
    RigSolver::new(&map_for(&ENGINE), &skeleton).expect("the map fits")
}

#[test]
fn a_baked_gait_is_one_cycle_with_its_travel_as_root_motion() {
    let profile = locomotion();
    let solver = solver(&profile);
    let request = BakeRequest::Gait {
        stance: "crouch".into(),
        speed: 2.34,
        heading_degrees: 0.,
        steady: false,
        cycles: 1.,
        fps: 30.,
    };
    let clip = bake(&profile, &solver, &request, None).expect("the crouch walk bakes");
    clip.validate(solver.skeleton())
        .expect("the clip fits its skeleton");
    let gait = profile.gait("crouch").expect("crouch");
    let cycle = Cycle::steady(&profile, gait, 0., 2.34, glam::Vec2::NEG_Y);
    let duration = 1. / cycle.cadence(&profile, gait);
    assert!((clip.duration - duration).abs() < 1e-5, "{}", clip.duration);
    let pose = |time: f32| clip.sample(solver.skeleton(), time);
    let end = pose(clip.duration).root.translation;
    assert!(
        (end.z + 2.34 * duration).abs() < 1e-4 && end.x.abs() < 1e-5,
        "{end}"
    );
    // One full cycle later the legs are back where they started.
    let [start, finish] = [pose(0.), pose(clip.duration)].map(|pose| pose.joints);
    for (from, to) in start.iter().zip(&finish) {
        assert!(from.rotation.angle_between(to.rotation) < 1e-3);
    }
    let error = bake(
        &profile,
        &solver,
        &BakeRequest::Posture {
            id: "dive".into(),
            seconds: 1.,
        },
        None,
    )
    .expect_err("no dive posture");
    assert!(error.to_string().contains("\"dive\""), "{error}");
}

/// A skeleton the size of a typical humanoid body: the test body with
/// three-joint fingers on each hand, 53 joints in all.
fn full_body(profile: &LocomotionProfile) -> Skeleton {
    body(&ENGINE, &rest_figure(&profile.figure), 1.)
}

/// Advancing locomotion, posing the figure and solving a 53-joint rig per
/// character per frame. Run in release:
/// `cargo test --release -p steelgum --lib measure_locomotion_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, run by hand in release"]
fn measure_locomotion_cost() {
    let profile = locomotion();
    let skeleton = full_body(&profile);
    assert_eq!(skeleton.joints().len(), 53);
    let solver = RigSolver::new(&map_for(&ENGINE), &skeleton).expect("the map fits");
    for characters in [1_usize, 100] {
        let mut states: Vec<Locomotion> = (0..characters).map(|_| Locomotion::new()).collect();
        let frames = 2000 / characters.min(20);
        let mut advance = std::time::Duration::ZERO;
        let mut solve = std::time::Duration::ZERO;
        let mut checksum = 0.;
        for frame in 0..frames {
            for (index, state) in states.iter_mut().enumerate() {
                let speed = 1. + (index % 7) as f32 + (frame as f32 * 0.01).sin();
                let start = Instant::now();
                let figure = state
                    .advance(&profile, &input([0., 0., -speed], "stand"), TICK)
                    .expect("stand");
                advance += start.elapsed();
                let start = Instant::now();
                let pose = solver.pose(&figure, &profile.feet, &Detail::open());
                solve += start.elapsed();
                checksum += pose.joints[3].translation.y;
            }
        }
        let per = |total: std::time::Duration| total.as_secs_f64() * 1e6 / frames as f64;
        println!(
            "{characters} characters: {:.1} µs a frame advancing and posing, {:.1} µs solving the rig, {:.1} µs in all ({:.2} µs each); checksum {checksum:.1}",
            per(advance),
            per(solve),
            per(advance + solve),
            per(advance + solve) / characters as f64,
        );
    }
}

//! One figure drives two skeletons with different joint names and sizes.

use glam::{Mat4, Quat};

use super::*;
use crate::animation::figure::{Figure, Segment, Side};
use crate::animation::locomotion::{Cycle, LocomotionProfile, gait_figure, rest_figure};
use crate::animation::test_rigs::{ENGINE, OTHER, body, example_map, locomotion, map_for};

fn walking(profile: &LocomotionProfile, share: f32) -> Figure {
    let gait = profile.gait("stand").expect("stand");
    let length =
        Cycle::steady(profile, gait, 0., 1.4, glam::Vec2::NEG_Y).stride_length(profile, gait);
    let cycle = Cycle::steady(profile, gait, share * length, 1.4, glam::Vec2::NEG_Y);
    gait_figure(profile, gait, &cycle, false)
}

/// The turn a joint made from rest.
fn turn(solver: &RigSolver, world: &[Mat4], joint: &str) -> Quat {
    let index = solver.skeleton().require(joint).expect("joint");
    let rest = solver.skeleton().world(&solver.skeleton().rest_pose())[index];
    Quat::from_mat4(&(world[index] * rest.inverse())).normalize()
}

#[test]
fn the_rest_figure_leaves_every_joint_at_rest() {
    let profile = locomotion();
    let rest = rest_figure(&profile.figure);
    let skeleton = body(&ENGINE, &rest, 1.);
    let solver = RigSolver::new(&map_for(&ENGINE), &skeleton).expect("the map fits");
    let pose = solver.pose(solver.rest_figure(), &profile.feet, &Detail::open());
    for (joint, local) in skeleton.joints().iter().zip(&pose.joints) {
        let moved = local.translation.distance(joint.rest.translation);
        let turned = local.rotation.angle_between(joint.rest.rotation);
        assert!(
            moved < 1e-4 && turned < 1e-3,
            "{}: {moved} m, {turned} rad",
            joint.name
        );
    }
}

/// The same walking figure turns each limb of two differently named and
/// sized skeletons the same way, along the figure's own segments.
#[test]
fn one_figure_retargets_onto_two_rigs() {
    let profile = locomotion();
    let rest = rest_figure(&profile.figure);
    let small = body(&ENGINE, &rest, 1.);
    let large = body(&OTHER, &rest, 1.1);
    let solvers = [
        RigSolver::new(&map_for(&ENGINE), &small).expect("the engine names fit"),
        RigSolver::new(&map_for(&OTHER), &large).expect("the other names fit"),
    ];
    for share in [0., 0.3, 0.6] {
        let figure = walking(&profile, share);
        let worlds = solvers
            .each_ref()
            .map(|solver| solver.world(&figure, &profile.feet, &Detail::open()));
        for side in Side::BOTH {
            let engine_arm = (ENGINE.arm)(side);
            let other_arm = (OTHER.arm)(side);
            let engine_leg = (ENGINE.leg)(side);
            let other_leg = (OTHER.leg)(side);
            let limbs = [
                (Segment::upper_arm(side), &engine_arm[1], &other_arm[1]),
                (Segment::forearm(side), &engine_arm[2], &other_arm[2]),
                (Segment::thigh(side), &engine_leg[0], &other_leg[0]),
                (Segment::shin(side), &engine_leg[1], &other_leg[1]),
            ];
            for (segment, engine, other) in limbs {
                let [start, end] = segment.ends();
                let wanted = (figure[end] - figure[start]).normalize();
                for (solver, world, joint) in [
                    (&solvers[0], &worlds[0], engine.as_str()),
                    (&solvers[1], &worlds[1], other.as_str()),
                ] {
                    let rest = solver.rest_figure();
                    let from = (rest[end] - rest[start]).normalize();
                    let posed = turn(solver, world, joint) * from;
                    assert!(
                        posed.dot(wanted) > 0.9999,
                        "{joint} at {share}: {posed} not {wanted}"
                    );
                }
            }
            // The feet roll the same way on both rigs.
            let feet = [
                turn(&solvers[0], &worlds[0], &engine_leg[2]),
                turn(&solvers[1], &worlds[1], &other_leg[2]),
            ];
            assert!(
                feet[0].angle_between(feet[1]) < 1e-3,
                "{side:?} foot at {share}"
            );
        }
        // An undriven joint follows its parent: the toe stays on the foot.
        for (solver, world, names) in [
            (&solvers[0], &worlds[0], &ENGINE),
            (&solvers[1], &worlds[1], &OTHER),
        ] {
            let [_, _, foot, toe] = (names.leg)(Side::Left);
            assert!(turn(solver, world, &toe).angle_between(turn(solver, world, &foot)) < 1e-4);
        }
    }
}

#[test]
fn a_map_that_does_not_fit_names_the_joint_and_the_facing() {
    let profile = locomotion();
    let rest = rest_figure(&profile.figure);
    let other = body(&OTHER, &rest, 1.);
    let error = RigSolver::new(&map_for(&ENGINE), &other).expect_err("the names differ");
    assert!(
        matches!(&error, SolveError::UnknownJoint { pointer, .. } if pointer == "/anchors/0/joints/0"),
        "{error}"
    );
    // A body facing +Z has its left shoulder on +X: it fits only a map
    // that says so.
    let mut turned = rest;
    for point in &mut turned.points {
        point.x = -point.x;
        point.z = -point.z;
    }
    let backward = body(&ENGINE, &turned, 1.);
    assert!(matches!(
        RigSolver::new(&map_for(&ENGINE), &backward),
        Err(SolveError::Facing { .. })
    ));
    let mut map = map_for(&ENGINE);
    map.forward = ModelForward::PositiveZ;
    let solver = RigSolver::new(&map, &backward).expect("the map faces +Z");
    let figure = solver.rest_figure();
    for point in [
        FigurePoint::Pelvis,
        FigurePoint::ShoulderLeft,
        FigurePoint::AnkleRight,
    ] {
        assert!(figure[point].distance(rest[point]) < 1e-5, "{point:?}");
    }
    // The rest figure poses the turned body at rest, in its own space.
    let world = solver.world(figure, &profile.feet, &Detail::open());
    let at_rest = backward.world(&backward.rest_pose());
    for (posed, rest) in world.iter().zip(&at_rest) {
        assert!(posed.abs_diff_eq(*rest, 1e-4));
    }
}

#[test]
fn rig_map_rules_name_the_value_at_fault() {
    let mut map = example_map();
    map.anchors.pop();
    map.joints[1].joint = map.joints[0].joint.clone();
    let pointers: Vec<String> = check(&map)
        .into_iter()
        .map(|problem| problem.pointer)
        .collect();
    assert_eq!(pointers, ["/anchors", "/joints/1/joint"]);
}

#[test]
fn a_forearm_takes_its_share_of_a_held_hands_roll() {
    let profile = locomotion();
    let rest = rest_figure(&profile.figure);
    let skeleton = body(&ENGINE, &rest, 1.);
    let solver = RigSolver::new(&map_for(&ENGINE), &skeleton).expect("the map fits");
    let figure = *solver.rest_figure();
    let hand = skeleton.require("hand_r").expect("hand");
    let forearm = skeleton.require("lowerarm_r").expect("forearm");
    let at_rest = solver.world(&figure, &profile.feet, &Detail::open());
    // Roll the right hand a quarter turn about its forearm.
    let [_, elbow, wrist] = Side::Right.arm();
    let axis = (figure[wrist] - figure[elbow]).normalize();
    let roll = Quat::from_axis_angle(axis, std::f32::consts::FRAC_PI_2);
    let mut detail = Detail::open();
    detail.hands[Side::Right.index()].frame =
        Some(glam::Mat3::from_quat(roll) * hand_frame(&at_rest, &skeleton));
    let world = solver.world(&figure, &profile.feet, &detail);
    let turned =
        |index: usize| Quat::from_mat4(&(world[index] * at_rest[index].inverse())).normalize();
    let (_, hand_angle) = turned(hand).to_axis_angle();
    let (_, forearm_angle) = turned(forearm).to_axis_angle();
    assert!(
        (hand_angle - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "{hand_angle}"
    );
    assert!(
        (forearm_angle - hand_angle * 0.5).abs() < 1e-2,
        "{forearm_angle}"
    );
}

/// The rest frame of the right hand as the solver reads it: fingers toward
/// the middle knuckle, palm square to the knuckles.
fn hand_frame(world: &[Mat4], skeleton: &crate::animation::Skeleton) -> glam::Mat3 {
    let at = |name: &str| {
        world[skeleton.require(name).expect("joint")]
            .w_axis
            .truncate()
    };
    let fingers = at("middle_01_r") - at("hand_r");
    let across = at("index_01_r") - at("pinky_01_r");
    hand_basis(fingers, across.cross(fingers))
}

#[test]
fn fingers_and_forearms_need_a_hand_on_their_side() {
    let mut map = example_map();
    map.joints.retain(|joint| {
        !matches!(
            joint.driver,
            Driver::Hand {
                side: Side::Left,
                ..
            }
        )
    });
    let pointers: Vec<String> = check(&map)
        .into_iter()
        .map(|problem| problem.pointer)
        .collect();
    assert!(!pointers.is_empty());
    assert!(
        pointers.iter().all(|pointer| pointer.ends_with("/driver")),
        "{pointers:?}"
    );
}

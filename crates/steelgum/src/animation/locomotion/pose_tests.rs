//! Posed figures through whole cycles: limbs keep their length, knees bend
//! forward, planted feet hold still on the floor, gaits ease without
//! snapping, and feet reach slopes and steps.

use glam::{Vec2, Vec3};

use super::tests::{TICK, example, input};
use super::*;
use crate::animation::figure::{FigurePoint, POINT_COUNT, Segment};
use crate::animation::ik::{Leg, conform};

/// Standing still, walking, the default pace and a sprint, then the crouch walk.
const GAITS: [(f32, &str); 5] = [
    (0., "stand"),
    (1.4, "stand"),
    (4.5, "stand"),
    (7.4, "stand"),
    (2.34, "crouch"),
];
const HEADINGS: [[f32; 2]; 5] = [[0., -1.], [1., 0.], [-1., 0.], [0., 1.], [0.7, -0.7]];

/// `samples` figures through one cycle of a steady gait, with the ground
/// covered so far.
fn cycle(speed: f32, heading: [f32; 2], stance: &str, samples: usize) -> Vec<(f32, Figure)> {
    let profile = example();
    let gait = profile.gait(stance).expect("the example has the stance");
    let heading = Vec2::from_array(heading);
    let length = Cycle::steady(&profile, gait, 1., speed, heading).stride_length(&profile, gait);
    (0..samples)
        .map(|step| {
            let along = step as f32 / samples as f32 * length;
            let cycle = Cycle::steady(&profile, gait, along, speed, heading);
            (along, gait_figure(&profile, gait, &cycle, false))
        })
        .collect()
}

/// The way a figure's feet point back, from its hips.
fn back(figure: &Figure) -> Vec3 {
    let across = (figure[FigurePoint::HipRight] - figure[FigurePoint::HipLeft]).with_y(0.);
    Vec3::new(-across.z, 0., across.x).normalize()
}

fn floor(stance: &str) -> f32 {
    // The ankle's height on a level foot, less the foot's lowest end.
    (if stance == "crouch" { 0.08 } else { 0.09 }) - 0.07
}

const LIMBS: [Segment; 8] = [
    Segment::ThighLeft,
    Segment::ShinLeft,
    Segment::ThighRight,
    Segment::ShinRight,
    Segment::UpperArmLeft,
    Segment::ForearmLeft,
    Segment::UpperArmRight,
    Segment::ForearmRight,
];

#[test]
fn posed_limbs_keep_their_segment_lengths() {
    let profile = example();
    let rest = rest_figure(&profile.figure);
    let mut figures = Vec::new();
    for (speed, stance) in GAITS {
        for heading in HEADINGS {
            figures.extend(
                cycle(speed, heading, stance, 24)
                    .into_iter()
                    .map(|(_, figure)| figure),
            );
        }
    }
    figures.extend(
        cycle(1.1, [0., -1.], "prone", 12)
            .into_iter()
            .map(|(_, f)| f),
    );
    for figure in &figures {
        for segment in LIMBS {
            let error = (figure.length(segment) - rest.length(segment)).abs();
            assert!(error < 0.01, "{segment:?} is off by {error}");
        }
    }
}

#[test]
fn knees_bend_forward_and_feet_stay_above_the_floor() {
    let profile = example();
    let legs = super::legs(&profile);
    for (speed, stance) in GAITS {
        for heading in HEADINGS {
            for (_, figure) in cycle(speed, heading, stance, 24) {
                let back = back(&figure);
                for side in Side::BOTH {
                    let [hip, knee, ankle] = side.leg().map(|point| figure[point]);
                    let ahead = ((hip + ankle) * 0.5 - knee).dot(back);
                    assert!(
                        ahead > -1e-3,
                        "{speed} m/s {heading:?}: knee bends back by {ahead}"
                    );
                    let rest_lean = legs[side.index()].rest_lean;
                    for end in profile.feet.ends([hip, knee, ankle], back, rest_lean) {
                        assert!(
                            end.y > floor(stance) - 5e-3,
                            "{speed} m/s {heading:?}: {end}"
                        );
                    }
                }
                let gap = figure[FigurePoint::AnkleLeft].distance(figure[FigurePoint::AnkleRight]);
                assert!(gap > 0.1, "{speed} m/s {heading:?}: the feet collide");
            }
        }
    }
}

/// With the body travelling, a foot end on the floor stays where it
/// touched down: the cycle matches the ground speed.
#[test]
fn a_foot_end_on_the_floor_holds_still() {
    let profile = example();
    let legs = super::legs(&profile);
    for (speed, stance) in GAITS.into_iter().filter(|(speed, _)| *speed > 0.) {
        for heading in HEADINGS {
            let samples = 120;
            let figures = cycle(speed, heading, stance, samples);
            let gait = profile.gait(stance).expect("stance");
            let length = Cycle::steady(&profile, gait, 0., speed, Vec2::from_array(heading))
                .stride_length(&profile, gait);
            for side in Side::BOTH {
                let mut touched: [Option<Vec3>; 2] = [None; 2];
                let mut slide: f32 = 0.;
                // Two cycles, so a stance that wraps the cycle stays whole.
                for lap in 0..2 {
                    for (along, figure) in &figures {
                        let along = along + lap as f32 * length;
                        let leg = side.leg().map(|point| figure[point]);
                        let rest_lean = legs[side.index()].rest_lean;
                        let ends = profile.feet.ends(leg, back(figure), rest_lean);
                        for (end, point) in ends.into_iter().enumerate() {
                            let point = point + Vec3::new(heading[0], 0., heading[1]) * along;
                            if point.y > floor(stance) + 0.003 {
                                touched[end] = None;
                                continue;
                            }
                            let first = *touched[end].get_or_insert(point);
                            slide = slide.max((point - first).with_y(0.).length());
                        }
                    }
                }
                // Under 3 cm: the diagonal heading is not quite unit length,
                // so its travel runs 1% short of the cycle's.
                assert!(
                    slide < 0.03,
                    "{speed} m/s {heading:?}: the {side:?} foot slides {slide:.3} m"
                );
            }
        }
    }
}

#[test]
fn starting_stopping_and_turning_ease_without_snapping() {
    let profile = example();
    let mut locomotion = Locomotion::new();
    let mut previous = locomotion
        .advance(&profile, &input([0.; 3], "stand"), TICK)
        .expect("stand");
    // Walk off, sprint, turn into a side step and a backpedal, then stop.
    let legs = [
        ([0., 0., -1.4], 40),
        ([0., 0., -7.4], 60),
        ([4.5, 0., 0.], 60),
        ([0., 0., 4.5], 60),
        ([0., 0., 0.], 60),
    ];
    for (velocity, ticks) in legs {
        for _ in 0..ticks {
            let figure = locomotion
                .advance(&profile, &input(velocity, "stand"), TICK)
                .expect("stand");
            for point in 0..POINT_COUNT {
                // A foot or knee swinging into a sprint moves fastest, under
                // 19 m/s.
                let step = figure.points[point].distance(previous.points[point]);
                assert!(step < 0.31, "point {point} jumps {step} m at {velocity:?}");
            }
            previous = figure;
        }
    }
    let settled = Locomotion::new()
        .advance(&profile, &input([0.; 3], "stand"), TICK)
        .expect("stand");
    for point in 0..POINT_COUNT {
        let gap = previous.points[point].distance(settled.points[point]);
        assert!(gap < 0.01, "point {point} settles, {gap} m away");
    }
}

/// The ground's height at a point of the figure's space.
type Ground = Box<dyn Fn(Vec2) -> f32>;

/// Standing on a slope, each ankle keeps its height above the ground under
/// it; on a step, one foot stands on the step and the other on the floor.
#[test]
fn feet_reach_slopes_and_steps_and_legs_keep_their_length() {
    let profile = example();
    let legs: [Leg; 2] = super::legs(&profile);
    let rest = rest_figure(&profile.figure);
    let slope = 15_f32.to_radians().tan();
    let grounds: [(&str, Ground); 3] = [
        // Rising ahead (-Z).
        (
            "uphill ahead",
            Box::new(move |point: Vec2| -point.y * slope),
        ),
        // Rising to the left (-X).
        ("across", Box::new(move |point: Vec2| -point.x * slope)),
        // A 15 cm step under the left foot only.
        (
            "step",
            Box::new(|point: Vec2| if point.x < 0. { 0.15 } else { 0. }),
        ),
    ];
    for (name, ground) in grounds {
        for (_, flat) in
            cycle(1.4, [0., -1.], "stand", 12)
                .into_iter()
                .chain(cycle(0., [0., -1.], "crouch", 1))
        {
            let mut figure = flat;
            conform(&mut figure, legs, &ground);
            for side in Side::BOTH {
                let ankle = side.leg()[2];
                let under = ground(Vec2::new(figure[ankle].x, figure[ankle].z));
                let height = figure[ankle].y - under;
                // The ankle moves along the slope a little as the knee bends,
                // so allow the slope's rise over a centimetre.
                assert!(
                    (height - flat[ankle].y).abs() < 0.01,
                    "{name}: the {side:?} ankle stands {height} m up, not {}",
                    flat[ankle].y
                );
                for segment in [Segment::thigh(side), Segment::shin(side)] {
                    let error = (figure.length(segment) - rest.length(segment)).abs();
                    assert!(error < 0.01, "{name}: {segment:?} is off by {error}");
                }
            }
            // The body never rises off its lower foot.
            assert!(figure[FigurePoint::Pelvis].y <= flat[FigurePoint::Pelvis].y + 1e-5);
        }
    }
}

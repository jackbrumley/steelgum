//! A body on its feet, still or moving in any stride.
//!
//! The legs and pelvis come from the stride. The spine keeps out of part of
//! the pelvis bob and leans into the travel, and the shoulders stay square
//! to the facing while the hips turn and twist under them, so a held item
//! rides steadily. Empty hands swing against the legs.

use std::f32::consts::TAU;

use glam::Vec3;

use super::cycle::{Cycle, table};
use super::profile::{Gait, LocomotionProfile, Stride};
use super::stride::{Lower, legs};
use crate::animation::figure::{Figure, FigurePoint, Segment, Side, turn};
use crate::animation::ik::{Leg, bend, smooth};

pub(super) fn pose(
    profile: &LocomotionProfile,
    gait: &Gait,
    stride: &Stride,
    cycle: &Cycle,
    rest: &Figure,
    steady: bool,
) -> Figure {
    let leg_lengths = Side::BOTH.map(|side| Leg::of(rest, side));
    let lower = legs(profile, gait, stride, cycle, leg_lengths, steady);
    let mut figure = *rest;
    figure[FigurePoint::Pelvis] = lower.pelvis;
    for side in Side::BOTH {
        for (point, placed) in side.leg().into_iter().zip(lower.legs[side.index()]) {
            figure[point] = placed;
        }
    }
    let lean = lean(stride, cycle) * if steady { stride.steady.lean_share } else { 1. };
    let chest_height = stride.torso.chest[1];
    for (point, offset) in stride.torso.points() {
        let offset = Vec3::from_array(offset);
        // Points below the chest keep out of a share of the bob that grows
        // with their height.
        let steady_share = if chest_height > 0. {
            (offset.y / chest_height).clamp(0., 1.) * stride.spine_steady
        } else {
            stride.spine_steady
        };
        figure[point] = lower.pelvis
            + Vec3::new(
                lean.x * offset.y + offset.x,
                offset.y - lower.bob * steady_share,
                lean.z * offset.y + offset.z,
            );
    }
    arms(&mut figure, stride, cycle, &lower, rest);
    figure
}

fn arms(figure: &mut Figure, stride: &Stride, cycle: &Cycle, lower: &Lower, rest: &Figure) {
    let chest = figure[FigurePoint::Chest];
    let shoulder_turn = -stride.counter_twist * lower.twist;
    let arms = &stride.arms;
    for side in Side::BOTH {
        let sign = side.sign();
        let [shoulder, elbow, wrist] = side.arm();
        let mirror = |[x, y, z]: [f32; 3]| Vec3::new(sign * x, y, z);
        figure[shoulder] = chest + turn(mirror(stride.shoulder), shoulder_turn);
        // Arms swing against their own side's leg.
        let offset = if side == Side::Left { 0. } else { 0.5 };
        let swing = table(&arms.swing, cycle.speed())
            * lower.moving
            * (TAU * (cycle.phase() + offset)).cos()
            * lower.ahead;
        let reach =
            mirror(arms.reach) + Vec3::from_array(arms.run_reach) * lower.run + Vec3::Z * swing;
        let (bent, reached) = bend(
            figure[shoulder],
            figure[shoulder] + reach,
            rest.length(Segment::upper_arm(side)),
            rest.length(Segment::forearm(side)),
            mirror(arms.elbow_pole),
        );
        figure[elbow] = bent;
        figure[wrist] = reached;
    }
}

/// Lean per metre up the spine: into the travel, less when backward.
fn lean(stride: &Stride, cycle: &Cycle) -> Vec3 {
    let heading = cycle.heading();
    let amount = table(&stride.lean, cycle.speed()) * smooth(cycle.speed());
    let amount = if heading.y > 0. {
        amount * stride.backward_lean_share
    } else {
        amount
    };
    Vec3::new(heading.x * amount, 0., heading.y * amount)
}

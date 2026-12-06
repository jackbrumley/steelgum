//! The legs and pelvis of a body on its feet, from its cycle.
//!
//! Each foot is planted for the duty share of its cycle and slides back
//! under the body at exactly ground speed, so it stays put on the ground.
//! It then swings forward on a smooth arc that leaves and meets the ground
//! at ground speed, lifted clear of it. The knees follow by two-bone
//! inverse kinematics from hip to ankle, and each foot rolls from heel to
//! toe. The pelvis bobs, sways over the stance foot, drops on the swing
//! side and twists with the stride, while the hips turn toward a sideways
//! travel.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use super::cycle::{Cycle, table};
use super::profile::{Gait, LocomotionProfile, Stride};
use crate::animation::figure::{Side, turn};
use crate::animation::ik::{Leg, plant, smooth};

/// The pelvis and legs of a moving body.
pub(super) struct Lower {
    pub pelvis: Vec3,
    /// Hip, knee and ankle, left then right.
    pub legs: [[Vec3; 3]; 2],
    /// The pelvis bob, which the upper body takes part of.
    pub bob: f32,
    /// How far into a run, from walking at 0 to running at 1.
    pub run: f32,
    /// How far under way, from standing still at 0 to 1.
    pub moving: f32,
    /// The pelvis twist about the hips' turn, in radians.
    pub twist: f32,
    /// How much the travel runs forward (1) or backward (-1) to the hips.
    pub ahead: f32,
}

pub(super) fn legs(
    profile: &LocomotionProfile,
    gait: &Gait,
    stride: &Stride,
    cycle: &Cycle,
    legs: [Leg; 2],
    steady: bool,
) -> Lower {
    let speed = cycle.speed();
    let moving = smooth(speed / stride.under_way_speed);
    let duty = cycle.duty(gait);
    let length = cycle.stride_length(profile, gait);
    // Below the run duty both feet leave the ground between steps.
    let [run_start, run_full] = stride.run_between_duty;
    let run = smooth((run_start - duty) / (run_start - run_full));
    let phase = cycle.phase();
    let heading = cycle.heading();
    let travel = Vec3::new(heading.x, 0., heading.y);
    let hips_turn = cycle.turn();
    let ahead = travel.dot(turn(Vec3::NEG_Z, hips_turn));
    // The left foot's mid-stance: the body is over it, the right leg swings.
    let stance_middle = TAU * (phase - duty * 0.5);
    let sway = &stride.sway;
    let twist = -sway.twist_degrees.to_radians() * ahead * moving * (TAU * phase).cos();
    let yaw = hips_turn + twist;
    let (drop, bob) = if steady {
        (&stride.steady.drop, &stride.steady.bob)
    } else {
        (&sway.drop, &sway.bob)
    };
    let bob = table(bob, speed) * (1. - 2. * run) * (2. * stance_middle).cos();
    let side_sway = -sway.side_metres * moving * (1. - 0.6 * run) * stance_middle.cos();
    let hip_drop = sway.hip_drop_metres * moving * stance_middle.cos();
    let side = turn(Vec3::X, hips_turn);
    let pelvis = Vec3::new(
        side.x * side_sway,
        stride.pelvis_height - table(drop, speed) * moving + bob,
        side.z * side_sway + stride.seat,
    );
    let back = turn(Vec3::Z, yaw);
    let lift = table(&sway.lift, speed);
    let stance = duty * length;
    let behind = stride.plant_behind * stance;
    let placed = Side::BOTH.map(|side_of| {
        let sign = side_of.sign();
        let offset = if side_of == Side::Left { 0. } else { 0.5 };
        let mut hip = pelvis
            + turn(
                Vec3::new(sign * stride.hip[0], stride.hip[1], stride.hip[2]),
                yaw,
            );
        // The stance hip rises and the swing hip drops.
        hip.y -= sign * hip_drop;
        let phase = (phase + offset).rem_euclid(1.);
        let (along, up, out) = if phase < duty {
            (stance * (0.5 - phase / duty) - behind, 0., 0.)
        } else {
            swing(
                (phase - duty) / (1. - duty),
                stance,
                behind,
                length * (1. - duty),
                lift,
                stride.swing_out * moving,
            )
        };
        let moving_foot = turn(
            Vec3::new(
                sign * (stride.width + stride.side_step_width * cycle.lateral() + out),
                0.,
                -stride.lead,
            ),
            hips_turn,
        );
        let still = Vec3::from_array(match side_of {
            Side::Left => stride.still_left,
            Side::Right => stride.still_right,
        });
        let mut foot = still + (moving_foot - still) * moving + travel * along;
        foot.y = stride.ankle_height + up;
        foot.z += stride.seat;
        let [x, y, z] = stride.knee_pole;
        let pole = turn(Vec3::new(sign * x, y, z), yaw);
        let (knee, ankle) = plant(&profile.feet, legs[side_of.index()], hip, foot, pole, back);
        [hip, knee, ankle]
    });
    Lower {
        pelvis,
        legs: placed,
        bob,
        run,
        moving,
        twist,
        ahead,
    }
}

/// A swinging foot `share` of the way through its swing: how far along
/// the travel, how high and how far out. A Hermite curve leaves and lands
/// at the stance's ground speed, `slope` metres over the swing.
fn swing(share: f32, stance: f32, behind: f32, slope: f32, lift: f32, out: f32) -> (f32, f32, f32) {
    let slope = -slope;
    let start = -stance * 0.5 - behind;
    let end = stance * 0.5 - behind;
    let (s2, s3) = (share * share, share * share * share);
    let along = start * (2. * s3 - 3. * s2 + 1.)
        + end * (3. * s2 - 2. * s3)
        + slope * (s3 - 2. * s2 + share)
        + slope * (s3 - s2);
    let arc = (PI * share.powf(0.75)).sin();
    (along, lift * arc, out * arc)
}

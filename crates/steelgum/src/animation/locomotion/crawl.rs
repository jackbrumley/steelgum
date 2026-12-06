//! Lying on the front, head up. The crawl is contralateral: each elbow
//! reaches with the opposite knee, which draws up and out to the side.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use super::cycle::Cycle;
use super::profile::{Crawl, CrawlReach};
use crate::animation::figure::{Figure, FigurePoint, Segment, Side};
use crate::animation::ik::{bend, smooth};

pub(super) fn pose(crawl: &Crawl, cycle: &Cycle, rest: &Figure) -> Figure {
    let moving = smooth(cycle.speed() / crawl.under_way_speed);
    let angle = cycle.phase() * TAU;
    let sway = crawl.sway_metres * moving * angle.sin();
    let base = Vec3::new(0., crawl.pelvis_height, 0.);
    let mut figure = *rest;
    figure[FigurePoint::Pelvis] = base + Vec3::X * sway;
    for ((point, offset), share) in crawl.torso.points().into_iter().zip(crawl.torso_sway) {
        figure[point] = base + Vec3::from_array(offset) + Vec3::X * (sway * share);
    }
    let chest = figure[FigurePoint::Chest];
    let pelvis = figure[FigurePoint::Pelvis];
    for side in Side::BOTH {
        let sign = side.sign();
        let mirror = |[x, y, z]: [f32; 3]| Vec3::new(sign * x, y, z);
        let offset = if side == Side::Left { 0. } else { PI };
        // The left arm moves with the right leg, and the right arm with the left leg.
        let arm = share(&crawl.wrist, moving, (angle + offset).cos());
        let leg = share(&crawl.ankle, moving, (angle + offset + PI).cos());
        let [shoulder, elbow, wrist] = side.arm();
        figure[shoulder] = chest + mirror(crawl.shoulder);
        let target = reach(&crawl.wrist, sign, arm, chest.z);
        let (bent, reached) = bend(
            figure[shoulder],
            target,
            rest.length(Segment::upper_arm(side)),
            rest.length(Segment::forearm(side)),
            mirror(crawl.wrist.pole),
        );
        figure[elbow] = bent;
        figure[wrist] = reached;
        let [hip, knee, ankle] = side.leg();
        figure[hip] = pelvis + mirror(crawl.hip);
        // A drawn leg brings the foot up toward the hip, so the knee swings out.
        let target = reach(&crawl.ankle, sign, leg, figure[hip].z);
        let (bent, reached) = bend(
            figure[hip],
            target,
            rest.length(Segment::thigh(side)),
            rest.length(Segment::shin(side)),
            mirror(crawl.ankle.pole),
        );
        figure[knee] = bent;
        figure[ankle] = reached;
    }
    figure
}

/// How far through its reach a limb is: its still share lying still, and
/// half a cosine wave over the cycle once under way.
fn share(limb: &CrawlReach, moving: f32, wave: f32) -> f32 {
    limb.still + (0.5 + 0.5 * wave - limb.still) * moving
}

/// The limb's target: across from the centre line, up from the ground and
/// along from `along_from`, the chest's or the hip's Z.
fn reach(limb: &CrawlReach, sign: f32, share: f32, along_from: f32) -> Vec3 {
    let [x, y, z] = limb.start;
    let [reach_x, reach_y, reach_z] = limb.reach;
    Vec3::new(
        sign * (x + reach_x * share),
        y + reach_y * share,
        along_from + z + reach_z * share,
    )
}

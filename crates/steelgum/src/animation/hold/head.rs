//! Bringing the head down onto a sight line.
//!
//! The neck swings from the chest and the head tilts on the neck until the
//! dominant eye sits on its target. Of the tilts that do, the head takes the
//! one with the least neck stretch, bend, nod and sideways cant.

use glam::Vec3;

use super::profile::HoldProfile;
use crate::animation::figure::{Figure, FigurePoint};

pub(super) fn put_eye(figure: &mut Figure, profile: &HoldProfile, eye: Vec3, flat: Vec3) {
    let fit = &profile.head;
    let chest = figure[FigurePoint::Chest];
    let lower = figure[FigurePoint::Neck].distance(chest);
    let upper = figure[FigurePoint::Head].distance(figure[FigurePoint::Neck]);
    let spine = (figure[FigurePoint::Neck] - chest).normalize_or(Vec3::Y);
    let right = flat.cross(Vec3::Y).normalize_or(Vec3::X);
    let step = fit.step_degrees.to_radians();
    let steps = (fit.tilt_degrees.to_radians() / step) as i32;
    let mut best = (f32::MAX, Vec3::Y, spine * lower);
    for side in -steps..=steps {
        for ahead in -steps / 4..=steps {
            let (side, ahead) = (side as f32 * step, ahead as f32 * step);
            let axis = (Vec3::Y + right * side.tan() + flat * ahead.tan()).normalize();
            let neck = neck_for(profile, eye, axis, flat, upper);
            let reach = neck - chest;
            let stretch = (reach.length() - lower).abs() / fit.stretch_metres;
            let bend = reach.angle_between(spine);
            let cant = side * fit.cant_stiffness;
            let cost = stretch * stretch + bend * bend + ahead * ahead + cant * cant;
            if cost < best.0 {
                best = (cost, axis, reach);
            }
        }
    }
    let (_, axis, reach) = best;
    figure[FigurePoint::Neck] = chest + reach.normalize_or(spine) * lower;
    figure[FigurePoint::Head] = figure[FigurePoint::Neck] + axis * upper;
}

/// Where the neck must be for a head along `axis` to put the eye at `eye`.
fn neck_for(profile: &HoldProfile, eye: Vec3, axis: Vec3, flat: Vec3, upper: f32) -> Vec3 {
    let face = flat.reject_from_normalized(axis).normalize_or(flat);
    let right = face.cross(axis);
    let [up_head, ahead_of_head] = profile.eye.from_head;
    let across = profile.eye.from_neck[2] * profile.primary_side.sign();
    eye - axis * (upper / 2. + up_head) - face * ahead_of_head - right * across
}

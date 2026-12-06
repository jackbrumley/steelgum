//! Placing a held item and bringing the body to it.
//!
//! The item is placed first: a braced item's brace point goes in the
//! primary shoulder along the aim, and an unbraced one is held out in front
//! of the eye, or carried ahead of the chest at the ready. The shoulders
//! lift and turn, the arms reach for the item's hand frames and the head
//! comes down onto the sight line. The body never moves the item.

use glam::{Affine3A, Mat3, Vec3};

use super::frames::{HandFrame, ItemHold};
use super::profile::{HoldProfile, HoldStyle};
use super::{HoldMode, head};
use crate::animation::figure::{Figure, FigurePoint, Segment, Side};
use crate::animation::ik::bend;

/// The aim's axes in the figure's space.
#[derive(Clone, Copy, Debug)]
pub(super) struct Axes {
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
    /// `forward` flattened onto the ground.
    pub flat: Vec3,
}

impl Axes {
    pub fn new(yaw: f32, pitch: f32) -> Self {
        let (yaw_sin, yaw_cos) = yaw.sin_cos();
        let (pitch_sin, pitch_cos) = pitch.sin_cos();
        let right = Vec3::new(yaw_cos, 0., -yaw_sin);
        let forward = Vec3::new(-yaw_sin * pitch_cos, pitch_sin, -yaw_cos * pitch_cos);
        Self {
            right,
            up: right.cross(forward),
            forward,
            flat: Vec3::new(-yaw_sin, 0., -yaw_cos),
        }
    }

    /// The item's model axes in the figure's space: +X right, +Y up, -Z
    /// ahead.
    pub fn item(&self) -> Mat3 {
        Mat3::from_cols(self.right, self.up, -self.forward)
    }
}

/// Where the held item and the eye ended up.
pub(super) struct Placed {
    /// The item's model space in the figure's space.
    pub item: Affine3A,
    pub axes: Axes,
    /// Where the eye sights, when aiming.
    pub eye: Option<Vec3>,
}

pub(super) fn place(
    figure: &mut Figure,
    profile: &HoldProfile,
    style: &HoldStyle,
    item: &ItemHold,
    mode: HoldMode,
    [yaw, pitch]: [f32; 2],
) -> Placed {
    let primary = profile.primary_side;
    let support = other(primary);
    let lengths = Side::BOTH.map(|side| {
        [Segment::upper_arm(side), Segment::forearm(side)].map(|segment| figure.length(segment))
    });
    let aiming = mode == HoldMode::Aim;
    let share = if aiming { 1. } else { style.ready.share };
    // An upright torso drops the item at the ready; lying down it stays
    // along the ground.
    let upright = (figure[FigurePoint::Chest] - figure[FigurePoint::Pelvis])
        .normalize_or(Vec3::Y)
        .y
        .max(0.);
    let pitch = if aiming {
        pitch
    } else {
        -style.ready.pitch_degrees.to_radians() * upright
    };
    let axes = Axes::new(yaw, pitch);
    let [primary_shoulder, support_shoulder] = [primary, support].map(|side| side.arm()[0]);
    // Upright, the shoulders shrug up into the item; lying down they stay
    // on the ground.
    figure[primary_shoulder].y += style.shoulder_lift[0] * share * upright;
    figure[support_shoulder].y += style.shoulder_lift[1] * share * upright;
    if aiming {
        lean(figure, style, &axes);
    }
    if item.brace.is_some() {
        blade(figure, style, &axes, share * primary.sign());
    }
    let sight = Vec3::from_array(item.sight);
    let mut eye_target = None;
    let (anchor_model, anchor) = match item.brace.map(Vec3::from_array) {
        Some(brace) => (brace, brace_point(figure, style, primary, axes.forward)),
        None if aiming => {
            let eye = unbraced_eye(figure, profile, style, &axes, upright);
            eye_target = Some(eye);
            (sight, eye + axes.forward * style.unbraced.reach)
        }
        None => {
            let [ahead, up] = style.ready.carry;
            let carry = figure[FigurePoint::Chest] + axes.flat * ahead + Vec3::Y * up;
            (Vec3::from_array(item.primary.at), carry)
        }
    };
    let turn = axes.item();
    let item_space = Affine3A::from_mat3_translation(turn, anchor - turn * anchor_model);
    let poles = [style.elbow_poles.primary, style.elbow_poles.support]
        .map(|[toward, up]| axes.right * primary.sign() * toward + axes.up * up);
    let hands = [
        (primary, Some(&item.primary), poles[0]),
        (support, item.support.as_ref(), poles[1]),
    ];
    for (side, hand, pole) in hands {
        let Some(hand) = hand else {
            continue;
        };
        let [shoulder, elbow, wrist] = side.arm();
        let [upper, lower] = lengths[side.index()];
        let target = item_space.transform_point3(wrist_of(profile, hand));
        let (bent, reached) = bend(figure[shoulder], target, upper, lower, pole);
        figure[elbow] = bent;
        figure[wrist] = reached;
    }
    if let Some(brace) = item.brace.filter(|_| aiming) {
        // The eye sits on the sight line at the cheek weld, or further back
        // when that would bring it nearer the sight than its relief.
        let eye_z = (sight.z + style.sight_relief).max(brace[2] - style.cheek_weld);
        eye_target = Some(item_space.transform_point3(Vec3::new(sight.x, sight.y, eye_z)));
    }
    if let Some(eye) = eye_target {
        head::put_eye(figure, profile, eye, axes.flat);
    }
    Placed {
        item: item_space,
        axes,
        eye: eye_target.filter(|_| aiming),
    }
}

fn other(side: Side) -> Side {
    match side {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}

/// The torso leans into an item at the aim.
fn lean(figure: &mut Figure, style: &HoldStyle, axes: &Axes) {
    let [lower, upper] = style.lean;
    figure[FigurePoint::LowerSpine] += axes.flat * lower;
    for point in [
        FigurePoint::Chest,
        FigurePoint::Neck,
        FigurePoint::Head,
        FigurePoint::ShoulderLeft,
        FigurePoint::ShoulderRight,
    ] {
        figure[point] += axes.flat * upper;
    }
}

/// The shoulders turn about the chest, support side forward, by `blade` of
/// the style's turn, behind a braced item.
fn blade(figure: &mut Figure, style: &HoldStyle, axes: &Axes, blade: f32) {
    let chest = figure[FigurePoint::Chest];
    let (sin, cos) = (style.blade_degrees.to_radians() * blade).sin_cos();
    for point in [FigurePoint::ShoulderLeft, FigurePoint::ShoulderRight] {
        let offset = figure[point] - chest;
        let across = offset.dot(axes.right);
        let ahead = offset.dot(axes.flat);
        figure[point] = chest
            + Vec3::Y * offset.y
            + axes.right * (across * cos + ahead * sin)
            + axes.flat * (ahead * cos - across * sin);
    }
}

/// The primary shoulder's brace point, which turns with the torso.
fn brace_point(figure: &Figure, style: &HoldStyle, primary: Side, forward: Vec3) -> Vec3 {
    let shoulder = figure[primary.arm()[0]];
    let across = (shoulder - figure[other(primary).arm()[0]]).normalize_or(Vec3::X);
    let spine = figure[FigurePoint::Chest] - figure[FigurePoint::Pelvis];
    let up = spine.reject_from_normalized(across).normalize_or(Vec3::Y);
    let out = up.cross(across) * primary.sign();
    let [inward, above, ahead] = style.brace;
    shoulder + across * inward + up * above + out * ahead + forward * style.brace_along_aim
}

/// An unbraced item's eye, from the neck so a tilted head does not move
/// it. Lying down, the head stays low over the shoulders.
fn unbraced_eye(
    figure: &Figure,
    profile: &HoldProfile,
    style: &HoldStyle,
    axes: &Axes,
    upright: f32,
) -> Vec3 {
    let mut eye = eye_from_neck(figure, profile, axes.right, axes.flat);
    let shoulders =
        (figure[FigurePoint::ShoulderLeft].y + figure[FigurePoint::ShoulderRight].y) / 2.;
    let [lying, standing] = style.unbraced.eye_above_shoulders;
    eye.y = eye
        .y
        .min(shoulders + lying * (1. - upright) + standing * upright);
    eye
}

/// The dominant eye of a figure whose face turns along `flat`.
pub(super) fn eye_from_neck(
    figure: &Figure,
    profile: &HoldProfile,
    right: Vec3,
    flat: Vec3,
) -> Vec3 {
    let [ahead, up, across] = profile.eye.from_neck;
    figure[FigurePoint::Neck]
        + Vec3::Y * up
        + flat * ahead
        + right * across * profile.primary_side.sign()
}

/// A hand frame's wrist in the item's space: behind the palm's middle by
/// half the hand's thickness, then back along the fingers by half its
/// length.
fn wrist_of(profile: &HoldProfile, hand: &HandFrame) -> Vec3 {
    let [at, palm, fingers] = [hand.at, hand.palm, hand.fingers].map(Vec3::from_array);
    at - palm * profile.hand.half_thickness - fingers * profile.hand.half_length
}

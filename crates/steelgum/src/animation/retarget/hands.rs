//! Hands, forearm twist and digits: what a skeleton's hands do beyond the
//! figure's wrists. A free hand stays rigid with its forearm and its digits
//! curl by a fixed amount. A hand that holds an item turns to the item's
//! hand frame, its forearm takes part of that turn, its digits curl by the
//! grasp the item names and reach for the item's contact points.

use glam::{Affine3A, Mat3, Mat4, Quat, Vec3};

use crate::animation::figure::{Curl, Digit, Side};

/// What the figure's seventeen points cannot say about a pose: each
/// hand's turn and digits, and which way the face looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Detail {
    /// Left, then right.
    pub hands: [HandPose; 2],
    /// The face's flat direction in the figure's space when a held item
    /// turns it, such as a head lowered onto a sight. Without one the head
    /// faces square to the shoulders.
    pub face: Option<Vec3>,
    pub reach: Reach,
}

impl Detail {
    /// Free hands with straight digits, as the skeleton rests.
    pub fn open() -> Self {
        Self {
            hands: [HandPose::open(), HandPose::open()],
            face: None,
            reach: Reach::NONE,
        }
    }
}

/// One hand's turn, curl and contacts.
#[derive(Clone, Debug, PartialEq)]
pub struct HandPose {
    /// The hand's frame in the figure's space: the fingers' direction, the
    /// palm's normal and their cross product, as columns. Without one the
    /// hand stays rigid with its forearm.
    pub frame: Option<Mat3>,
    pub curl: Curl,
    /// Points the digits' tips reach for, in the figure's space.
    pub contacts: Vec<Contact>,
}

impl HandPose {
    pub fn open() -> Self {
        Self {
            frame: None,
            curl: Curl::STRAIGHT,
            contacts: Vec::new(),
        }
    }
}

/// A digit's tip on a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub digit: Digit,
    pub at: Vec3,
}

/// How digits reach their contacts: the tip lies beyond the last knuckle
/// by `tip_share` of the segment before it, and each knuckle turns, tip
/// first, for `passes` passes. A finger's knuckles hinge about the hand's
/// bend axis and stay within `bend_degrees` of straight, and its base also
/// swings sideways at most `spread_degrees`. The thumb's base is a saddle:
/// its knuckles turn freely, at most `step_degrees` a pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub tip_share: f32,
    pub passes: u32,
    pub step_degrees: f32,
    pub bend_degrees: [f32; 2],
    pub spread_degrees: f32,
}

impl Reach {
    pub const NONE: Self = Self {
        tip_share: 0.,
        passes: 0,
        step_degrees: 0.,
        bend_degrees: [0., 0.],
        spread_degrees: 0.,
    };
}

/// A hand's posed axes in the figure's space: the axis its digits curl
/// about and its palm's normal.
#[derive(Clone, Copy, Debug)]
pub(super) struct HandAxes {
    pub bend: Vec3,
    pub palm: Vec3,
}

impl HandAxes {
    pub fn posed(hand: &HandBind, world: Mat4, bind: Mat4) -> Self {
        let turn = Quat::from_mat4(&(world * bind.inverse())).normalize();
        Self {
            bend: turn * hand.bend(),
            palm: turn * hand.basis.y_axis,
        }
    }
}

/// A hand's rest frame in the figure's space.
#[derive(Clone, Copy, Debug)]
pub(super) struct HandBind {
    pub joint: usize,
    pub basis: Mat3,
}

impl HandBind {
    /// The hand of `side` from its joints' rest positions: `middle` along
    /// its length, `index` and `little` across it.
    pub fn new(side: Side, joint: usize, [wrist, middle, index, little]: [Vec3; 4]) -> Self {
        let fingers = (middle - wrist).normalize_or(Vec3::NEG_Y);
        let across = index - little;
        // The index finger is on the thumb's side, so the palm's normal
        // turns with the hand's side.
        let palm = match side {
            Side::Right => across.cross(fingers),
            Side::Left => fingers.cross(across),
        };
        Self {
            joint,
            basis: hand_basis(fingers, palm),
        }
    }

    /// The axis the digits curl about, toward the palm.
    pub fn bend(&self) -> Vec3 {
        self.basis.z_axis
    }
}

/// Fingers along the first column, the palm along the second.
pub fn hand_basis(fingers: Vec3, palm: Vec3) -> Mat3 {
    let fingers = fingers.normalize_or(Vec3::NEG_Y);
    let palm = palm.reject_from_normalized(fingers).normalize_or(Vec3::Z);
    Mat3::from_cols(fingers, palm, fingers.cross(palm))
}

/// A hand turned to `target` with its wrist at `wrist`.
pub(super) fn held_hand(hand: &HandBind, bind: Affine3A, target: Mat3, wrist: Vec3) -> Affine3A {
    let turn = target * hand.basis.transpose();
    Affine3A::from_mat3_translation(turn * Mat3::from(bind.matrix3), wrist)
}

/// A digit's knuckle curled by `degrees` about its hand's bend axis, from
/// its parent's posed transform.
pub(super) fn curled(
    parent_world: Mat4,
    parent_bind: Affine3A,
    bind: Affine3A,
    bend: Vec3,
    degrees: f32,
) -> Mat4 {
    let relative = parent_bind.inverse() * bind;
    let axis = (Mat3::from(parent_bind.matrix3).inverse() * bend).normalize_or(Vec3::X);
    // Pivot at this joint's own knuckle, in the parent's space.
    let bent = Affine3A::from_translation(relative.translation.into())
        * Affine3A::from_axis_angle(axis, degrees.to_radians())
        * Affine3A::from_mat3(Mat3::from(relative.matrix3));
    parent_world * Mat4::from(bent)
}

/// The turn about the forearm, `share` of the way from where the hand
/// would point rigid with the forearm to where it points.
pub(super) fn forearm_twist(
    [forearm_world, forearm_bind]: [Mat4; 2],
    [hand_world, hand_bind]: [Mat4; 2],
    palm: Vec3,
    [elbow, wrist]: [Vec3; 2],
    share: f32,
) -> Mat4 {
    let axis = (wrist - elbow).normalize_or(Vec3::Y);
    let turn_of = |world: Mat4, bind: Mat4| Quat::from_mat4(&(world * bind.inverse())).normalize();
    let rigid = turn_of(forearm_world, forearm_bind) * palm;
    let actual = turn_of(hand_world, hand_bind) * palm;
    let twist = signed_angle(
        rigid.reject_from_normalized(axis),
        actual.reject_from_normalized(axis),
        axis,
    );
    let turn = Mat4::from_translation(elbow)
        * Mat4::from_axis_angle(axis, twist * share)
        * Mat4::from_translation(-elbow);
    turn * forearm_world
}

fn signed_angle(from: Vec3, to: Vec3, axis: Vec3) -> f32 {
    from.cross(to).dot(axis).atan2(from.dot(to))
}

/// One digit's joints, base first, and its tip in the last joint's rest
/// space.
pub(super) struct DigitChain<'a> {
    joints: &'a [usize],
    tip: Vec3,
}

impl<'a> DigitChain<'a> {
    /// `None` for a digit with fewer than two joints, which has no segment
    /// to place a tip along.
    pub fn new(joints: &'a [usize], binds: &[Mat4], tip_share: f32) -> Option<Self> {
        let [.., before, last] = joints else {
            return None;
        };
        let [before_rest, last_rest] =
            [binds[*before], binds[*last]].map(|bind| bind.w_axis.truncate());
        let tip = binds[*last]
            .inverse()
            .transform_point3(last_rest + (last_rest - before_rest) * tip_share);
        Some(Self { joints, tip })
    }

    fn tip(&self, world: &[Mat4]) -> Vec3 {
        let last = self.joints[self.joints.len() - 1];
        world[last].transform_point3(self.tip)
    }

    /// The turn about `axis` at `knuckle` that best brings the tip to
    /// `target`.
    fn toward(&self, world: &[Mat4], knuckle: usize, axis: Vec3, target: Vec3) -> f32 {
        let pivot = world[self.joints[knuckle]].w_axis.truncate();
        let from = (self.tip(world) - pivot).reject_from_normalized(axis);
        let to = (target - pivot).reject_from_normalized(axis);
        signed_angle(from, to, axis)
    }

    /// Turns `knuckle` and the joints beyond it about `axis`.
    fn turn(&self, world: &mut [Mat4], knuckle: usize, axis: Vec3, angle: f32) {
        let pivot = world[self.joints[knuckle]].w_axis.truncate();
        let turn = Mat4::from_translation(pivot)
            * Mat4::from_axis_angle(axis, angle)
            * Mat4::from_translation(-pivot);
        for &joint in &self.joints[knuckle..] {
            world[joint] = turn * world[joint];
        }
    }

    /// Turns the knuckles freely, tip first, at most `step_degrees` a pass,
    /// to bring the tip to `target`.
    pub fn reach_freely(&self, world: &mut [Mat4], target: Vec3, reach: Reach) {
        let step = reach.step_degrees.to_radians();
        for _ in 0..reach.passes {
            for knuckle in (0..self.joints.len()).rev() {
                let pivot = world[self.joints[knuckle]].w_axis.truncate();
                let from = self.tip(world) - pivot;
                let to = target - pivot;
                let Some(axis) = from.cross(to).try_normalize() else {
                    continue;
                };
                self.turn(world, knuckle, axis, from.angle_between(to).min(step));
            }
        }
    }

    /// Hinges the knuckles about the hand's bend axis, tip first, and
    /// swings the base sideways about the palm's normal, keeping each
    /// within the reach's limits, to bring the tip to `target`. Every
    /// knuckle starts bent by `curl_degrees`.
    pub fn reach_hinged(
        &self,
        world: &mut [Mat4],
        target: Vec3,
        reach: Reach,
        axes: HandAxes,
        curl_degrees: f32,
    ) {
        let [least, most] = reach.bend_degrees.map(f32::to_radians);
        let spread = reach.spread_degrees.to_radians();
        let mut bent = vec![curl_degrees.to_radians(); self.joints.len()];
        let mut swung = 0.;
        for _ in 0..reach.passes {
            for knuckle in (0..self.joints.len()).rev() {
                let wanted = bent[knuckle] + self.toward(world, knuckle, axes.bend, target);
                let limited = wanted.clamp(least, most) - bent[knuckle];
                bent[knuckle] += limited;
                self.turn(world, knuckle, axes.bend, limited);
            }
            let wanted = swung + self.toward(world, 0, axes.palm, target);
            let limited = wanted.clamp(-spread, spread) - swung;
            swung += limited;
            self.turn(world, 0, axes.palm, limited);
        }
    }
}

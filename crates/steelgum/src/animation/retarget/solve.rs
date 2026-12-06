//! Turning posed figures into one skeleton's poses.

use glam::{Affine3A, Mat3, Mat4, Quat, Vec3};

use super::hands::{self, Detail, DigitChain, HandAxes, HandBind};
use super::{Driver, ModelForward, RigMap};
use crate::animation::figure::{
    Digit, Figure, FigurePoint, POINT_COUNT, SEGMENT_COUNT, Segment, Side,
};
use crate::animation::ik::Feet;
use crate::animation::{Pose, Skeleton, Transform};

/// A rig map that does not fit a skeleton.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SolveError {
    #[error("the rig map's {pointer} names a joint the skeleton lacks: {message}")]
    UnknownJoint { pointer: String, message: String },
    #[error(
        "the rig map's forward puts the skeleton's left side on the wrong side: turned to face -Z, its left shoulder anchor is at x = {x}, right of its right shoulder; set forward to the way the model faces"
    )]
    Facing { x: f32 },
    #[error(
        "the rig map's {pointer} drives a root joint as a finger; a finger curls from its parent"
    )]
    RootFinger { pointer: String },
    #[error("the rig map's {pointer} drives a {side:?} finger, but no joint is the {side:?} hand")]
    NoHand { pointer: String, side: Side },
}

/// A joint's driver, resolved to skeleton indices.
#[derive(Clone, Copy, Debug)]
enum Resolved {
    Rest,
    Segment(Segment),
    Blend {
        segments: [Segment; 2],
        share: f32,
        pivot: FigurePoint,
    },
    Collar(Side),
    Foot(Side),
    Hand(Side),
    Forearm(Side, f32),
    Finger {
        side: Side,
        digit: Digit,
        parent: usize,
        /// The hand's curl axis in the figure's space at rest.
        bend: Vec3,
    },
}

/// A rig map checked against one skeleton, ready to pose it.
#[derive(Clone, Debug)]
pub struct RigSolver {
    skeleton: Skeleton,
    drivers: Vec<Resolved>,
    /// Each joint's world matrix at rest in the figure's space, facing -Z.
    rest_world: Vec<Mat4>,
    /// Turns the model's space into the figure's.
    facing: Mat4,
    /// The figure as the skeleton stands at rest.
    rest: Figure,
    /// Each segment's frame on the rest figure, inverted.
    rest_segments: [Affine3A; SEGMENT_COUNT],
    /// Left, then right.
    hands: [Option<HandBind>; 2],
    /// Each side's digits' joints, base first.
    digits: [[Vec<usize>; 5]; 2],
}

impl RigSolver {
    pub fn new(map: &RigMap, skeleton: &Skeleton) -> Result<Self, SolveError> {
        let facing = match map.forward {
            ModelForward::NegativeZ => Mat4::IDENTITY,
            ModelForward::PositiveZ => Mat4::from_rotation_y(std::f32::consts::PI),
        };
        let rest_world: Vec<Mat4> = skeleton
            .world(&skeleton.rest_pose())
            .into_iter()
            .map(|world| facing * world)
            .collect();
        let joint = |pointer: String, name: &str| {
            skeleton
                .joint(name)
                .ok_or_else(|| SolveError::UnknownJoint {
                    pointer,
                    message: skeleton.unknown(name),
                })
        };
        let mut rest = Figure {
            points: [Vec3::ZERO; POINT_COUNT],
        };
        for (index, anchor) in map.anchors.iter().enumerate() {
            let mut sum = Vec3::ZERO;
            for (at, name) in anchor.joints.iter().enumerate() {
                let joint = joint(format!("/anchors/{index}/joints/{at}"), name)?;
                sum += rest_world[joint].w_axis.truncate();
            }
            rest[anchor.point] = sum / anchor.joints.len() as f32
                + facing.transform_vector3(Vec3::from_array(anchor.offset));
        }
        if map.stack_spine {
            let pelvis = rest[FigurePoint::Pelvis];
            for point in [
                FigurePoint::LowerSpine,
                FigurePoint::Chest,
                FigurePoint::Neck,
                FigurePoint::Head,
            ] {
                rest[point].x = pelvis.x;
                rest[point].z = pelvis.z;
            }
        }
        let left = rest[FigurePoint::ShoulderLeft].x;
        if left >= rest[FigurePoint::ShoulderRight].x {
            return Err(SolveError::Facing { x: left });
        }
        let mut drivers = vec![Resolved::Rest; skeleton.joints().len()];
        let mut hands = [None, None];
        let mut digits: [[Vec<usize>; 5]; 2] = Default::default();
        for (index, driven) in map.joints.iter().enumerate() {
            let at = joint(format!("/joints/{index}/joint"), &driven.joint)?;
            drivers[at] = match &driven.driver {
                Driver::Segment { segment } => Resolved::Segment(*segment),
                Driver::Blend {
                    segments,
                    share,
                    pivot,
                } => Resolved::Blend {
                    segments: *segments,
                    share: *share,
                    pivot: *pivot,
                },
                Driver::Collar { side } => Resolved::Collar(*side),
                Driver::Foot { side } => Resolved::Foot(*side),
                Driver::Hand {
                    side,
                    middle,
                    index: index_finger,
                    little,
                } => {
                    let place = |name: &str, field: &str| {
                        joint(format!("/joints/{index}/driver/{field}"), name)
                            .map(|found| rest_world[found].w_axis.truncate())
                    };
                    let points = [
                        rest_world[at].w_axis.truncate(),
                        place(middle, "middle")?,
                        place(index_finger, "index")?,
                        place(little, "little")?,
                    ];
                    hands[side.index()] = Some(HandBind::new(*side, at, points));
                    Resolved::Hand(*side)
                }
                Driver::Forearm { side, twist } => Resolved::Forearm(*side, *twist),
                Driver::Finger { side, digit } => {
                    let parent =
                        skeleton.joints()[at]
                            .parent
                            .ok_or_else(|| SolveError::RootFinger {
                                pointer: format!("/joints/{index}/joint"),
                            })?;
                    digits[side.index()][digit.index()].push(at);
                    Resolved::Finger {
                        side: *side,
                        digit: *digit,
                        parent,
                        bend: Vec3::ZERO,
                    }
                }
            };
        }
        // Fingers curl about their hand's axis, once every hand is known.
        for (index, driven) in map.joints.iter().enumerate() {
            let Driver::Finger { side, .. } = driven.driver else {
                continue;
            };
            let hand = hands[side.index()].ok_or_else(|| SolveError::NoHand {
                pointer: format!("/joints/{index}/driver"),
                side,
            })?;
            let at = joint(format!("/joints/{index}/joint"), &driven.joint)?;
            if let Resolved::Finger { bend, .. } = &mut drivers[at] {
                *bend = hand.bend();
            }
        }
        for chain in digits.iter_mut().flatten() {
            chain.sort_unstable();
        }
        let rest_segments = Segment::ALL.map(|segment| frame(&rest, segment).inverse());
        Ok(Self {
            skeleton: skeleton.clone(),
            drivers,
            rest_world,
            facing,
            rest,
            rest_segments,
            hands,
            digits,
        })
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    /// The figure as the skeleton stands at rest.
    pub fn rest_figure(&self) -> &Figure {
        &self.rest
    }

    /// Each joint's world matrix in the model's space for a posed figure,
    /// with feet rolled by `feet`.
    pub fn world(&self, figure: &Figure, feet: &Feet, detail: &Detail) -> Vec<Mat4> {
        let back = self.facing.inverse();
        self.figure_world(figure, feet, detail)
            .into_iter()
            .map(|world| back * world)
            .collect()
    }

    /// The model-space direction of a figure-space offset, such as a bake's
    /// root travel.
    pub fn model_direction(&self, offset: Vec3) -> Vec3 {
        self.facing.inverse().transform_vector3(offset)
    }

    /// A figure-space transform, such as a held item's, in the model's
    /// space.
    pub fn model_matrix(&self, figure_space: Mat4) -> Mat4 {
        self.facing.inverse() * figure_space
    }

    /// Each joint's world matrix in the figure's space.
    fn figure_world(&self, figure: &Figure, feet: &Feet, detail: &Detail) -> Vec<Mat4> {
        let mut segments: [Affine3A; SEGMENT_COUNT] = Segment::ALL
            .map(|segment| frame(figure, segment) * self.rest_segments[segment.index()]);
        if let Some(face) = detail.face {
            let head = Segment::Head.index();
            segments[head] = facing_frame(figure, face) * self.rest_segments[head];
        }
        let mut world: Vec<Mat4> = Vec::with_capacity(self.drivers.len());
        for (index, (joint, driver)) in self.skeleton.joints().iter().zip(&self.drivers).enumerate()
        {
            let bind = Affine3A::from_mat4(self.rest_world[index]);
            let solved = match *driver {
                Resolved::Rest => {
                    let parent = joint.parent.map_or(self.facing, |parent| world[parent]);
                    world.push(parent * joint.rest.matrix());
                    continue;
                }
                Resolved::Segment(segment) => segments[segment.index()] * bind,
                Resolved::Blend {
                    segments: [from, to],
                    share,
                    pivot,
                } => {
                    let turn = rotation(segments[from.index()])
                        .slerp(rotation(segments[to.index()]), share);
                    pivot_turn(turn, self.rest[pivot], figure[pivot]) * bind
                }
                Resolved::Collar(side) => self.collar(figure, &segments, side) * bind,
                Resolved::Foot(side) => self.foot(figure, &segments, feet, side) * bind,
                Resolved::Hand(side) => {
                    match (&self.hands[side.index()], detail.hands[side.index()].frame) {
                        (Some(hand), Some(target)) => {
                            hands::held_hand(hand, bind, target, figure[side.arm()[2]])
                        }
                        _ => segments[Segment::forearm(side).index()] * bind,
                    }
                }
                Resolved::Forearm(side, _) => segments[Segment::forearm(side).index()] * bind,
                Resolved::Finger {
                    side,
                    digit,
                    parent,
                    bend,
                } => {
                    world.push(hands::curled(
                        world[parent],
                        Affine3A::from_mat4(self.rest_world[parent]),
                        bind,
                        bend,
                        detail.hands[side.index()].curl.degrees(digit),
                    ));
                    continue;
                }
            };
            world.push(Mat4::from(solved));
        }
        self.twist_and_reach(figure, detail, &mut world);
        world
    }

    /// Forearms take their share of the hands' roll, then digits reach
    /// for their contacts.
    fn twist_and_reach(&self, figure: &Figure, detail: &Detail, world: &mut [Mat4]) {
        for (index, driver) in self.drivers.iter().enumerate() {
            let Resolved::Forearm(side, share) = *driver else {
                continue;
            };
            let Some(hand) = &self.hands[side.index()] else {
                continue;
            };
            let [_, elbow, wrist] = side.arm();
            world[index] = hands::forearm_twist(
                [world[index], self.rest_world[index]],
                [world[hand.joint], self.rest_world[hand.joint]],
                hand.basis.y_axis,
                [figure[elbow], figure[wrist]],
                share,
            );
        }
        for side in Side::BOTH {
            let pose = &detail.hands[side.index()];
            let Some(hand) = &self.hands[side.index()] else {
                continue;
            };
            let axes = HandAxes::posed(hand, world[hand.joint], self.rest_world[hand.joint]);
            for contact in &pose.contacts {
                let joints = &self.digits[side.index()][contact.digit.index()];
                let Some(chain) = DigitChain::new(joints, &self.rest_world, detail.reach.tip_share)
                else {
                    continue;
                };
                match contact.digit {
                    Digit::Thumb => chain.reach_freely(world, contact.at, detail.reach),
                    finger => chain.reach_hinged(
                        world,
                        contact.at,
                        detail.reach,
                        axes,
                        pose.curl.degrees(finger),
                    ),
                }
            }
        }
    }

    /// The skeleton's local pose for a posed figure.
    pub fn pose(&self, figure: &Figure, feet: &Feet, detail: &Detail) -> Pose {
        let world = self.world(figure, feet, detail);
        Pose {
            joints: self.skeleton.local_from_world(&world),
            root: Transform::IDENTITY,
            attachments: Vec::new(),
        }
    }

    /// A collarbone turns with the spine, then swings from the chest to its
    /// shoulder. A frame built from that nearly straight line would roll
    /// at random as the shoulders lift and turn.
    fn collar(
        &self,
        figure: &Figure,
        segments: &[Affine3A; SEGMENT_COUNT],
        side: Side,
    ) -> Affine3A {
        let shoulder = side.arm()[0];
        let chest = rotation(segments[Segment::Spine.index()]);
        let rest_start = self.rest[FigurePoint::Chest];
        let rest_end = self.rest[shoulder];
        let start = figure[FigurePoint::Chest];
        let end = figure[shoulder];
        let rest_direction = chest * (rest_end - rest_start).normalize_or(Vec3::X);
        let posed = (end - start).normalize_or(rest_direction);
        let turn = Quat::from_rotation_arc(rest_direction, posed) * chest;
        pivot_turn(turn, rest_start.lerp(rest_end, 0.5), start.lerp(end, 0.5))
    }

    /// A foot takes the shin's lean up to the ankle's flex and tilts with
    /// any lean beyond it; it follows the shin when the shin lies down.
    fn foot(
        &self,
        figure: &Figure,
        segments: &[Affine3A; SEGMENT_COUNT],
        feet: &Feet,
        side: Side,
    ) -> Affine3A {
        let [hip, knee, ankle] = side.leg();
        let shin = (figure[ankle] - figure[knee]).normalize_or(Vec3::NEG_Y);
        let follow = rotation(segments[Segment::shin(side).index()]);
        let level = self.level_turn(figure);
        let rest_shin = level * (self.rest[ankle] - self.rest[knee]).normalize_or(Vec3::NEG_Y);
        let (axis, lean) = Quat::from_rotation_arc(rest_shin, shin).to_axis_angle();
        let thigh = figure[knee] - figure[hip];
        // The ankle swinging ahead of the knee lifts the toes.
        let toes_up = (shin - rest_shin).dot(level * Vec3::NEG_Z) > 0.;
        let flex = feet.ankle_flex(thigh.angle_between(shin), toes_up);
        let flexed = Quat::from_axis_angle(axis, (lean - flex).max(0.)) * level;
        let turn = follow.slerp(flexed, feet.level_share(shin.y.abs()));
        pivot_turn(turn, self.rest[ankle], figure[ankle])
    }

    /// The turn about +Y that brings the rest hips' forward to the posed
    /// hips' forward.
    fn level_turn(&self, figure: &Figure) -> Quat {
        let forward = |figure: &Figure| {
            Vec3::Y
                .cross(figure[FigurePoint::HipRight] - figure[FigurePoint::HipLeft])
                .with_y(0.)
                .normalize_or(Vec3::NEG_Z)
        };
        Quat::from_rotation_arc(forward(&self.rest), forward(figure))
    }
}

/// A segment's frame: at its middle, +Y along it, and its forward square to
/// the hips' or the shoulders' line.
fn frame(figure: &Figure, segment: Segment) -> Affine3A {
    let [start, end] = segment.ends().map(|point| figure[point]);
    let axis = (end - start).normalize_or(Vec3::Y);
    let (left, right) = if segment.turns_with_hips() {
        (FigurePoint::HipLeft, FigurePoint::HipRight)
    } else {
        (FigurePoint::ShoulderLeft, FigurePoint::ShoulderRight)
    };
    let across = figure[right] - figure[left];
    let rotation = across.cross(axis).try_normalize().map_or_else(
        || Quat::from_rotation_arc(Vec3::Y, axis),
        |forward| Quat::from_mat3(&Mat3::from_cols(axis.cross(forward), axis, forward)),
    );
    Affine3A::from_rotation_translation(rotation, start.lerp(end, 0.5))
}

/// The head's frame with its face toward `face`, flat in the figure's
/// space, on the head segment's own axes.
fn facing_frame(figure: &Figure, face: Vec3) -> Affine3A {
    let [start, end] = Segment::Head.ends().map(|point| figure[point]);
    let axis = (end - start).normalize_or(Vec3::Y);
    // A segment's third axis points behind the body.
    let behind = (-face).reject_from_normalized(axis).normalize_or(Vec3::Z);
    let rotation = Quat::from_mat3(&Mat3::from_cols(axis.cross(behind), axis, behind));
    Affine3A::from_rotation_translation(rotation, start.lerp(end, 0.5))
}

fn rotation(transform: Affine3A) -> Quat {
    Quat::from_mat3a(&transform.matrix3).normalize()
}

/// A turn about a point that moves from `from` to `to`.
fn pivot_turn(turn: Quat, from: Vec3, to: Vec3) -> Affine3A {
    Affine3A::from_translation(to) * Affine3A::from_quat(turn) * Affine3A::from_translation(-from)
}

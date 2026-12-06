//! Inverse kinematics on the biped figure: two-bone limbs, feet that roll
//! from heel to toe instead of sinking or sliding, and legs that reach
//! uneven ground such as slopes and steps.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::figure::{Figure, FigurePoint, Segment, Side};

/// Two-bone inverse kinematics: the middle joint and the end of a limb
/// from `root` reaching toward `target`.
///
/// The limb keeps its segment lengths `upper` and `lower`; an unreachable
/// target leaves the limb straight toward it. `pole` is the direction the
/// middle joint bends toward, such as forward for a knee. Returns the
/// middle joint and the end.
pub fn bend(root: Vec3, target: Vec3, upper: f32, lower: f32, pole: Vec3) -> (Vec3, Vec3) {
    let offset = target - root;
    let length = offset.length().max(1e-4);
    let direction = offset / length;
    let reach = length.clamp((upper - lower).abs() + 1e-3, upper + lower - 1e-3);
    let along = (upper * upper - lower * lower + reach * reach) / (2. * reach);
    let height = (upper * upper - along * along).max(0.).sqrt();
    // The part of the pole square to the limb sets the bend plane.
    let side = (pole - direction * pole.dot(direction))
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z);
    (
        root + direction * along + side * height,
        root + direction * reach,
    )
}

/// How a foot sits at the end of a leg. The figure has no foot points, so
/// the ankle flexes to keep the foot level until the shin leans past the
/// ankle's range, and then the foot tilts with the shin. A straight knee
/// flexes the ankle less than a bent one, as the calf crosses the knee: a
/// trailing heel lifts, and a deep crouch keeps its feet flat.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Feet {
    /// How far the ankle flexes toes-down before the foot tilts with the
    /// shin, in degrees, with the knee straight and then fully bent.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub toes_down_flex_degrees: [f32; 2],
    /// The same toes-up, as a heel strikes.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub toes_up_flex_degrees: [f32; 2],
    /// The knee bend, in degrees, over which the ankle's flex grows from
    /// its straight-knee value to its bent-knee value.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub knee_slack_degrees: [f32; 2],
    /// Shin steepness, the vertical share of its direction, over which a
    /// foot goes from following a lying shin, such as lying prone, to
    /// flexing at the ankle.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub level_between: [f32; 2],
    /// The toe tip from the ankle, as `[up, back]` metres along the foot,
    /// where back points to the heel.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub toe: [f32; 2],
    /// The heel from the ankle, as `[up, back]` metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub heel: [f32; 2],
}

impl Feet {
    /// How far the ankle flexes, in radians, before the foot tilts with its
    /// shin, for a knee bent by `knee_bend` radians.
    pub fn ankle_flex(&self, knee_bend: f32, toes_up: bool) -> f32 {
        let [straight, bent] = if toes_up {
            self.toes_up_flex_degrees
        } else {
            self.toes_down_flex_degrees
        };
        let [from, to] = self.knee_slack_degrees.map(f32::to_radians);
        let share = smooth((knee_bend - from) / (to - from));
        (straight + (bent - straight) * share).to_radians()
    }

    /// How much a foot flexes at the ankle rather than follows its shin.
    pub fn level_share(&self, shin_steepness: f32) -> f32 {
        let [from, to] = self.level_between;
        ((shin_steepness - from) / (to - from)).clamp(0., 1.)
    }

    /// Toes-down tilt, in radians, of the foot on this leg, seen from the
    /// side along the foot's `back` direction. `rest_lean` is the rest
    /// shin's lean, from [`rest_lean`].
    pub fn tilt(&self, [hip, knee, ankle]: [Vec3; 3], back: Vec3, rest_lean: f32) -> f32 {
        let thigh = knee - hip;
        let shin = ankle - knee;
        let length = shin.length().max(1e-4);
        // Positive when the ankle is further behind the knee than at rest.
        let lean = shin.dot(back).atan2(-shin.y) - rest_lean;
        let flex = self.ankle_flex(thigh.angle_between(shin), lean < 0.);
        let flexed = lean.signum() * (lean.abs() - flex).max(0.);
        lean + (flexed - lean) * self.level_share((shin.y / length).abs())
    }

    /// The foot's lowest end at this toes-down tilt, as `[up, back]` from
    /// the ankle, and the same end with the foot level.
    fn contact(&self, tilt: f32) -> (Vec2, Vec2) {
        let (sin, cos) = tilt.sin_cos();
        let ends = [self.toe, self.heel].map(|[up, back]| {
            (
                Vec2::new(up * cos + back * sin, back * cos - up * sin),
                Vec2::new(up, back),
            )
        });
        if ends[0].0.x <= ends[1].0.x {
            ends[0]
        } else {
            ends[1]
        }
    }

    /// The toe tip and heel of the foot on this leg, as the foot tilts.
    pub fn ends(&self, leg: [Vec3; 3], back: Vec3, rest_lean: f32) -> [Vec3; 2] {
        let (sin, cos) = self.tilt(leg, back, rest_lean).sin_cos();
        [self.toe, self.heel].map(|[up, along]| {
            let (up, along) = (up * cos + along * sin, along * cos - up * sin);
            leg[2] + back * along + Vec3::Y * up
        })
    }
}

/// A rest shin's lean back from straight down, in radians, as
/// [`Feet::tilt`] measures from: from the knee to the ankle of a figure
/// facing -Z.
pub fn rest_lean(knee: Vec3, ankle: Vec3) -> f32 {
    let shin = ankle - knee;
    shin.z.atan2(-shin.y)
}

/// A leg's segment lengths and the rest shin lean its foot measures from.
#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub thigh: f32,
    pub shin: f32,
    pub rest_lean: f32,
}

impl Leg {
    pub fn of(rest: &Figure, side: Side) -> Self {
        let [_, knee, ankle] = side.leg();
        Self {
            thigh: rest.length(Segment::thigh(side)),
            shin: rest.length(Segment::shin(side)),
            rest_lean: rest_lean(rest[knee], rest[ankle]),
        }
    }
}

/// Bends a leg toward `target`, the ankle of a level foot standing at its
/// height, with the foot facing away from `back`. A tilted foot rolls on
/// its lowest end: the ankle moves so that end stays where it would rest
/// on a level foot, lifting at the heel or the toe instead of sinking or
/// sliding. Returns the knee and the ankle.
pub fn plant(
    feet: &Feet,
    leg: Leg,
    hip: Vec3,
    target: Vec3,
    pole: Vec3,
    back: Vec3,
) -> (Vec3, Vec3) {
    let mut ankle = target;
    // Rolling the foot moves the ankle, which changes the tilt; a few
    // passes settle it.
    for _ in 0..8 {
        let (knee, reached) = bend(hip, ankle, leg.thigh, leg.shin, pole);
        let tilt = feet.tilt([hip, knee, reached], back, leg.rest_lean);
        let (posed, level) = feet.contact(tilt);
        ankle = target + back * (level.y - posed.y);
        ankle.y += level.x - posed.x;
    }
    bend(hip, ankle, leg.thigh, leg.shin, pole)
}

/// Fits a figure standing on flat ground at y = 0 onto uneven ground.
///
/// `ground` gives the ground's height at a point `[x, z]` of the figure's
/// own space, relative to the ground under the body, as a character
/// controller's ground point measures it. Each ankle keeps its height above
/// the ground under it; the body lowers as much as the lower foot needs,
/// and each leg bends to its ankle again with its knee on the same side.
pub fn conform(figure: &mut Figure, legs: [Leg; 2], ground: impl Fn(Vec2) -> f32) {
    let targets = Side::BOTH.map(|side| {
        let ankle = figure[side.leg()[2]];
        ankle + Vec3::Y * ground(Vec2::new(ankle.x, ankle.z))
    });
    // Lower the body so the lower foot reaches, but never raise it: a body
    // on a slope stands on its lower foot.
    let mut drop = targets
        .iter()
        .zip(Side::BOTH)
        .map(|(target, side)| (figure[side.leg()[2]].y - target.y).max(0.))
        .fold(0., f32::max);
    for (side, leg) in Side::BOTH.into_iter().zip(legs) {
        let hip = figure[side.leg()[0]] - Vec3::Y * drop;
        let reach = leg.thigh + leg.shin - 2e-3;
        let over = hip.distance(targets[side.index()]) - reach;
        if over > 0. {
            // Most of the overshoot is vertical, since the feet stand below
            // the hips; drop a little more to be sure.
            drop += over * 1.1;
        }
    }
    let lowered = |point: FigurePoint| {
        !Side::BOTH
            .iter()
            .any(|side| side.leg()[1..].contains(&point))
    };
    for point in FigurePoint::ALL.into_iter().filter(|point| lowered(*point)) {
        figure[point].y -= drop;
    }
    for (side, leg) in Side::BOTH.into_iter().zip(legs) {
        let [hip, knee, ankle] = side.leg();
        let middle = (figure[hip] + figure[ankle]) * 0.5;
        let pole = (figure[knee] - middle)
            .try_normalize()
            .unwrap_or(Vec3::NEG_Z);
        let (bent, reached) = bend(
            figure[hip],
            targets[side.index()],
            leg.thigh,
            leg.shin,
            pole,
        );
        figure[knee] = bent;
        figure[ankle] = reached;
    }
}

/// Smoothstep of `share`, clamped to 0..1.
pub fn smooth(share: f32) -> f32 {
    let share = share.clamp(0., 1.);
    share * share * (3. - 2. * share)
}

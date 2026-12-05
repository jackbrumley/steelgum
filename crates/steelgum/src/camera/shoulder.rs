//! A shoulder camera: behind and beside the subject's eye, pulled in by
//! surfaces, and moved to another spot round the eye when its own offset
//! has no room. A pure function of its inputs and the previous frame's
//! [`ShoulderState`], like the rest of the solver.
//!
//! Each frame the camera picks a place: the rig's own offset while all of
//! it is clear, or else the best scored of the own offset and the rig's
//! fallback spots (see [`ShoulderSpots`]). A change of place does not jump:
//! the camera keeps the offset it had and swings off the difference with
//! the rig's `move_seconds`. A surface between the eye and the camera still
//! pulls it in at once, and once clear it eases back out with
//! `ease_out_seconds`.

use glam::{Quat, Vec3};

use super::rig::{Shoulder, ShoulderFallback, ShoulderSpots};
use super::solve::{CollisionProbe, SubjectPose, look_rotation, view_rotation, yaw_pitch};

/// A swing shorter than this, in metres, has finished: the camera is on
/// its place's offset and needs no cast of its own.
const SWING_SETTLED: f32 = 0.001;

/// Where a shoulder camera is heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShoulderPlace {
    /// The rig's own offset.
    Own,
    /// The fallback spot at this index of the rig's spots.
    Spot(usize),
}

/// The state a shoulder camera carries from frame to frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoulderState {
    /// How far from the eye the camera was, so it eases back out after a
    /// surface pulled it in.
    pub distance: f32,
    /// The place it was heading for.
    pub place: ShoulderPlace,
    /// Its offset from the eye in the view's frame before any pull-in.
    pub offset: Vec3,
    /// What is left of a move between places: the offset is the place's
    /// offset plus this, and it shrinks to nothing over `move_seconds`.
    pub swing: Vec3,
    /// The converge distance along the aim, in metres, eased towards where
    /// the aim meets a surface.
    pub focus: f32,
}

/// One place the camera could take this frame, cast once.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    place: ShoulderPlace,
    offset: Vec3,
    /// How far along the offset the probe sphere gets, in metres.
    clear: f32,
}

/// A shoulder camera for an aim blend from 0 at the default offsets to 1 at
/// the aim offsets. It turns so its centre ray meets the subject's aim
/// where the aim first meets a surface, easing that distance with the
/// rig's `converge_seconds`.
pub fn shoulder(
    rig: &Shoulder,
    subject: &SubjectPose,
    view: Quat,
    aim: f32,
    previous: Option<ShoulderState>,
    probe: &dyn CollisionProbe,
    seconds: f32,
) -> (Vec3, Quat, ShoulderState) {
    let [yaw, pitch] = yaw_pitch(view);
    let [low, high] = rig.pitch_limits_degrees;
    let frame = view_rotation(yaw, pitch.clamp(low, high));
    let cast = |offset: Vec3| clear_distance(probe, subject.eye, frame * offset, rig.probe_radius);
    let chosen = choose(rig, aim, previous.map(|state| state.place), &cast);
    let swing = match (previous, &rig.fallback) {
        (Some(previous), ShoulderFallback::Spots(spots)) => {
            let left = if previous.place == chosen.place {
                previous.swing
            } else {
                previous.offset - chosen.offset
            };
            let swing = left * remaining(spots.move_seconds, seconds);
            if swing.length() < SWING_SETTLED {
                Vec3::ZERO
            } else {
                swing
            }
        }
        _ => Vec3::ZERO,
    };
    let offset = chosen.offset + swing;
    // Mid-swing the camera is off its place's offset, so it needs its own cast.
    let allowed = if swing == Vec3::ZERO {
        chosen.clear
    } else {
        cast(offset)
    };
    let distance = match previous {
        Some(previous) if allowed > previous.distance && rig.ease_out_seconds > 0. => {
            let share = 1. - remaining(rig.ease_out_seconds, seconds);
            previous.distance + (allowed - previous.distance) * share
        }
        _ => allowed,
    };
    let position = subject.eye + (frame * offset).normalize_or_zero() * distance;
    let aim_direction = view * Vec3::NEG_Z;
    let [nearest, reach] = rig.converge_metres;
    let hit = probe.clear_fraction(subject.eye, subject.eye + aim_direction * reach, 0.);
    let reached = (hit.clamp(0., 1.) * reach).max(nearest);
    let focus = match previous {
        Some(previous) => ease_by_ratio(previous.focus, reached, rig.converge_seconds, seconds),
        None => reached,
    };
    let target = subject.eye + aim_direction * focus;
    let rotation = look_rotation(target - position, view * Vec3::Y);
    let state = ShoulderState {
        distance,
        place: chosen.place,
        offset,
        swing,
        focus,
    };
    (position, rotation, state)
}

/// How far a sphere of `radius` gets from `eye` along `path` before it
/// touches a surface, in metres.
fn clear_distance(probe: &dyn CollisionProbe, eye: Vec3, path: Vec3, radius: f32) -> f32 {
    let length = path.length();
    if length <= f32::EPSILON {
        return 0.;
    }
    probe.clear_fraction(eye, eye + path, radius).clamp(0., 1.) * length
}

/// Ease `from` towards `to`, both above 0, with time constant
/// `time_constant`, in log space: halving and doubling a distance take the
/// same time.
fn ease_by_ratio(from: f32, to: f32, time_constant: f32, seconds: f32) -> f32 {
    if time_constant <= 0. {
        return to;
    }
    let share = 1. - remaining(time_constant, seconds);
    (from.ln() + (to.ln() - from.ln()) * share).exp()
}

/// The share of a gap left after `seconds` of easing with time constant
/// `time_constant`: none when the constant is 0.
fn remaining(time_constant: f32, seconds: f32) -> f32 {
    if time_constant > 0. {
        (-seconds.max(0.) / time_constant).exp()
    } else {
        0.
    }
}

/// The place for this frame. The rig's own offset wins outright while all
/// of it is clear, so open space costs one cast; otherwise every spot is
/// cast and scored.
fn choose(
    rig: &Shoulder,
    aim: f32,
    current: Option<ShoulderPlace>,
    cast: &dyn Fn(Vec3) -> f32,
) -> Candidate {
    let own_offset = blend(rig.offset, rig.aim_offset, aim);
    let own = Candidate {
        place: ShoulderPlace::Own,
        offset: own_offset,
        clear: cast(own_offset),
    };
    let ShoulderFallback::Spots(spots) = &rig.fallback else {
        return own;
    };
    let full = own_offset.length();
    if own.clear >= full {
        return own;
    }
    let stay = |place| {
        if current == Some(place) {
            spots.stay_bonus
        } else {
            0.
        }
    };
    let mut best = (
        score(spots, &own, full) + spots.own_bonus + stay(own.place),
        own,
    );
    for (index, spot) in spots.spots.iter().enumerate() {
        let offset = blend(spot.offset, spot.aim_offset, aim);
        let candidate = Candidate {
            place: ShoulderPlace::Spot(index),
            offset,
            clear: cast(offset),
        };
        let total = score(spots, &candidate, full) + spot.bonus + stay(candidate.place);
        // Strictly higher, so the earlier place wins a tie.
        if total > best.0 {
            best = (total, candidate);
        }
    }
    best.1
}

/// A place's score before bonuses: the distance it keeps from the eye,
/// from -1 at the eye through 0 at `inside_metres` to 1 at the rig's full
/// offset `full`, plus how well its direction frames the subject.
fn score(spots: &ShoulderSpots, candidate: &Candidate, full: f32) -> f32 {
    let inside = spots.inside_metres;
    let kept = if candidate.clear < inside {
        candidate.clear / inside - 1.
    } else if full > inside {
        ((candidate.clear - inside) / (full - inside)).min(1.)
    } else {
        1.
    };
    let framing = candidate
        .offset
        .normalize_or_zero()
        .dot(Vec3::from_array(spots.framing_axis))
        .clamp(0., 1.);
    kept + spots.framing_weight * framing
}

fn blend(offset: [f32; 3], aim_offset: [f32; 3], aim: f32) -> Vec3 {
    Vec3::from_array(offset).lerp(Vec3::from_array(aim_offset), aim)
}

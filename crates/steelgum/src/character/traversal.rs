//! Climbing onto a ledge and vaulting over an obstacle.
//!
//! A traversal is planned once, when the jump action starts it: the motor
//! finds the obstacle ahead with a body cast, its top and far face with
//! rays, and the landing with a ray down. The path then rises to clear the
//! top, crosses it and settles onto the landing, each part over a fixed
//! number of ticks. Every point along the path is checked before it starts,
//! and every tick checks it again, so a door closing on the path stops it.

use super::profile::TraversalSeconds;
use super::world::{Body, CharacterWorld, POSITION_QUANTUM};

/// Rays and casts start this far inside an obstacle's face or above its
/// top, so they do not graze the surface they measure.
const PROBE: f32 = 0.02;
/// Fit checks along each part of a planned path.
const PATH_SAMPLES: u32 = 16;
/// A climb lands on the obstacle's top within this distance.
const LANDING_TOLERANCE: f32 = 0.01;
/// A vault lands at least this far below the top, or it is a climb.
const VAULT_DROP: f32 = 0.03;
// Each tolerance stays well above the position step at the world's edge,
// so a climb or vault plans the same anywhere in the world.
const _: () = assert!(PROBE >= 8. * POSITION_QUANTUM);
const _: () = assert!(LANDING_TOLERANCE >= 8. * POSITION_QUANTUM);
const _: () = assert!(VAULT_DROP >= 8. * POSITION_QUANTUM);

/// The three parts of a traversal, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Phase {
    Rise,
    Cross,
    Drop,
}

impl Phase {
    fn index(self) -> usize {
        match self {
            Self::Rise => 0,
            Self::Cross => 1,
            Self::Drop => 2,
        }
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Rise => Some(Self::Cross),
            Self::Cross => Some(Self::Drop),
            Self::Drop => None,
        }
    }
}

/// A climb or vault under way.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(super) struct Traversal {
    /// The feet at the start, above the start, above the landing and on it.
    points: [[f32; 3]; 4],
    /// Ticks each phase takes.
    ticks: [u32; 3],
    phase: Phase,
    tick: u32,
}

/// What one tick of a traversal did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Advance {
    Moving([f32; 3]),
    /// Something now stands in the path; the body stays where it was.
    Blocked,
    Finished([f32; 3]),
}

/// The obstacle a climb or vault would cross: where the body touches it
/// and how high its top is.
struct Obstacle {
    /// How far the body travels before it touches the obstacle.
    distance: f32,
    /// The point on the obstacle's face where the body touches it, at the feet.
    contact: [f32; 2],
    top: f32,
}

/// The limits shared by both traversals.
pub(super) struct Reach {
    /// Anything up to this height above the feet is walked up, not crossed.
    pub step_height: f32,
    /// How far ahead the obstacle may be.
    pub reach: f32,
    pub max_height: f32,
    pub clearance: f32,
    pub seconds: TraversalSeconds,
}

/// Plan a climb onto the obstacle ahead, ending `forward` metres past its face.
pub(super) fn plan_climb(
    world: &impl CharacterWorld,
    body: Body,
    heading: [f32; 2],
    limits: &Reach,
    forward: f32,
    tick_seconds: f32,
) -> Option<Traversal> {
    let obstacle = obstacle(world, body, heading, limits)?;
    let [x, _, z] = body.feet;
    let travel = obstacle.distance + forward;
    let destination = [x + heading[0] * travel, z + heading[1] * travel];
    let above = obstacle.top + limits.clearance;
    let landing = ground_below(
        world,
        destination,
        above,
        limits.clearance + LANDING_TOLERANCE,
    )?;
    if (landing - obstacle.top).abs() > LANDING_TOLERANCE {
        return None;
    }
    path(
        world,
        body,
        destination,
        above,
        landing,
        limits,
        tick_seconds,
    )
}

/// Plan a vault over the obstacle ahead, no deeper than `max_depth`,
/// landing `beyond` metres past its far face and no more than `max_drop`
/// below the feet.
pub(super) fn plan_vault(
    world: &impl CharacterWorld,
    body: Body,
    heading: [f32; 2],
    limits: &Reach,
    [max_depth, max_drop, beyond]: [f32; 3],
    tick_seconds: f32,
) -> Option<Traversal> {
    let obstacle = obstacle(world, body, heading, limits)?;
    // A ray back from beyond the deepest vaultable face finds the far face.
    let [contact_x, contact_z] = obstacle.contact;
    let far_origin = [
        contact_x + heading[0] * max_depth,
        obstacle.top - PROBE,
        contact_z + heading[1] * max_depth,
    ];
    let back = [-heading[0], 0., -heading[1]];
    let from_far = world.cast_ray(far_origin, back, max_depth)?;
    if from_far <= 0. {
        // The ray started inside: the obstacle is deeper than a vault.
        return None;
    }
    let travel =
        obstacle.distance + (max_depth - from_far) + beyond + 2. * body.shape.reach_ahead();
    let [x, feet_y, z] = body.feet;
    let destination = [x + heading[0] * travel, z + heading[1] * travel];
    let above = obstacle.top + limits.clearance;
    let lowest = feet_y - max_drop;
    let landing = ground_below(world, destination, above, above - lowest)?;
    if landing > obstacle.top - VAULT_DROP {
        return None;
    }
    path(
        world,
        body,
        destination,
        above,
        landing,
        limits,
        tick_seconds,
    )
}

/// The obstacle ahead within reach whose top is above the step height
/// and within the traversal's highest top.
fn obstacle(
    world: &impl CharacterWorld,
    body: Body,
    heading: [f32; 2],
    limits: &Reach,
) -> Option<Obstacle> {
    let [x, y, z] = body.feet;
    let lifted = body.at([x, y + limits.step_height + PROBE, z]);
    let direction = [heading[0], 0., heading[1]];
    let distance = world.cast_body(lifted, direction, limits.reach)?;
    let ahead = distance + body.shape.reach_ahead();
    let contact = [x + heading[0] * ahead, z + heading[1] * ahead];
    // A ray down just inside the face, from the highest top crossed.
    let probe = [
        contact[0] + heading[0] * PROBE,
        y + limits.max_height + PROBE,
        contact[1] + heading[1] * PROBE,
    ];
    let span = limits.max_height - limits.step_height;
    let down = world.cast_ray(probe, [0., -1., 0.], span + PROBE)?;
    if down <= 0. {
        // The ray started inside: the obstacle is taller than the limit.
        return None;
    }
    Some(Obstacle {
        distance,
        contact,
        top: probe[1] - down,
    })
}

/// The height of the ground below `[x, z]`, searching down from `from` by `depth`.
fn ground_below(
    world: &impl CharacterWorld,
    [x, z]: [f32; 2],
    from: f32,
    depth: f32,
) -> Option<f32> {
    let down = world.cast_ray([x, from, z], [0., -1., 0.], depth)?;
    Some(from - down)
}

/// The path up, across and down, if the body fits all along it.
fn path(
    world: &impl CharacterWorld,
    body: Body,
    [x, z]: [f32; 2],
    above: f32,
    landing: f32,
    limits: &Reach,
    tick_seconds: f32,
) -> Option<Traversal> {
    let feet = body.feet;
    let points = [
        feet,
        [feet[0], above, feet[2]],
        [x, above, z],
        [x, landing, z],
    ];
    let clear = points.windows(2).all(|pair| {
        (1..=PATH_SAMPLES).all(|sample| {
            let point = interpolate(pair[0], pair[1], sample as f32 / PATH_SAMPLES as f32);
            world.body_fits(body.at(point))
        })
    });
    let ticks = |seconds: f32| ((seconds / tick_seconds).round() as u32).max(1);
    let seconds = limits.seconds;
    clear.then_some(Traversal {
        points,
        ticks: [
            ticks(seconds.rise),
            ticks(seconds.cross),
            ticks(seconds.drop),
        ],
        phase: Phase::Rise,
        tick: 0,
    })
}

impl Traversal {
    /// Move one tick along the path.
    pub(super) fn advance(&mut self, world: &impl CharacterWorld, body: Body) -> Advance {
        let index = self.phase.index();
        self.tick += 1;
        let amount = self.tick as f32 / self.ticks[index] as f32;
        let feet = interpolate(self.points[index], self.points[index + 1], amount);
        if !world.body_fits(body.at(feet)) {
            return Advance::Blocked;
        }
        if self.tick < self.ticks[index] {
            return Advance::Moving(feet);
        }
        self.tick = 0;
        match self.phase.next() {
            Some(next) => {
                self.phase = next;
                Advance::Moving(feet)
            }
            None => Advance::Finished(feet),
        }
    }
}

fn interpolate(start: [f32; 3], end: [f32; 3], amount: f32) -> [f32; 3] {
    std::array::from_fn(|axis| start[axis] + (end[axis] - start[axis]) * amount)
}

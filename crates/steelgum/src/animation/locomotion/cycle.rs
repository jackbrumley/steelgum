//! The walk cycle: how far through its stride a moving body is, how fast it
//! goes and which way, eased so the body moves smoothly between standing,
//! walking, running and sprinting, and between directions.

use std::f32::consts::PI;

use glam::Vec2;

use super::profile::{Gait, LocomotionProfile, SpeedTable};

/// A moving body's cycle. The default stands still facing ahead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cycle {
    /// The left foot's place in its cycle, from 0 at heel strike to 1.
    phase: f32,
    /// Eased ground speed, in metres per second.
    speed: f32,
    /// Eased travel direction in the body's frame: +X right, +Y back (the
    /// figure's +Z).
    heading: Vec2,
    /// How far the hips turn toward the travel, in radians about +Y:
    /// positive turns them left.
    turn: f32,
    /// The legs step backward rather than forward.
    backward: bool,
}

impl Default for Cycle {
    fn default() -> Self {
        Self {
            phase: 0.,
            speed: 0.,
            heading: Vec2::NEG_Y,
            turn: 0.,
            backward: false,
        }
    }
}

impl Cycle {
    /// A body that has travelled `distance` metres at a steady `speed`
    /// along `heading` in its own frame (+X right, +Y back), such as a
    /// demonstration or a baked clip.
    pub fn steady(
        profile: &LocomotionProfile,
        gait: &Gait,
        distance: f32,
        speed: f32,
        heading: Vec2,
    ) -> Self {
        let heading = heading.try_normalize().unwrap_or(Vec2::NEG_Y);
        let mut cycle = Self {
            phase: 0.,
            speed,
            heading,
            turn: 0.,
            backward: off_facing(heading).abs() > PI * 0.5,
        };
        cycle.turn = cycle.turn_target(profile);
        if speed > 0. {
            cycle.phase = (distance / cycle.stride_length(profile, gait)).rem_euclid(1.);
        }
        cycle
    }

    /// Moves the cycle on by `seconds` for a body moving at `velocity`,
    /// world X and Z in metres per second, while facing `yaw` radians.
    pub fn advance(
        &mut self,
        profile: &LocomotionProfile,
        gait: &Gait,
        velocity: Vec2,
        yaw: f32,
        seconds: f32,
    ) {
        let (sin, cos) = yaw.sin_cos();
        let local = Vec2::new(
            velocity.x * cos - velocity.y * sin,
            velocity.x * sin + velocity.y * cos,
        );
        let easing = &profile.easing;
        self.speed += (local.length() - self.speed) * ease(seconds, easing.speed_seconds);
        if let Some(target) = local.try_normalize().filter(|_| local.length() > 1e-3) {
            // Swing round toward the new heading, so a reversal turns
            // through the side rather than snapping.
            let from = off_facing(self.heading);
            let angle =
                from + wrap(off_facing(target) - from) * ease(seconds, easing.heading_seconds);
            self.heading = Vec2::new(angle.sin(), -angle.cos());
            let off = off_facing(self.heading).abs();
            let hips = &profile.hips;
            if !self.backward && off > hips.backward_beyond_degrees.to_radians() {
                self.backward = true;
            } else if self.backward && off < hips.forward_within_degrees.to_radians() {
                self.backward = false;
            }
        }
        self.turn += (self.turn_target(profile) - self.turn) * ease(seconds, easing.turn_seconds);
        self.phase = (self.phase + self.cadence(profile, gait) * seconds).rem_euclid(1.);
    }

    /// The left foot's place in its cycle, from 0 at heel strike to 1.
    pub fn phase(&self) -> f32 {
        self.phase
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Travel direction in the body's frame: +X right, +Y back.
    pub fn heading(&self) -> Vec2 {
        self.heading
    }

    /// The hips' turn toward the travel, in radians about +Y.
    pub fn turn(&self) -> f32 {
        self.turn
    }

    pub fn backward(&self) -> bool {
        self.backward
    }

    /// The share of the cycle each foot spends on the ground.
    pub fn duty(&self, gait: &Gait) -> f32 {
        match gait {
            Gait::Stride(stride) => table(&stride.duty, self.speed),
            Gait::Crawl(_) => 0.5,
        }
    }

    /// Ground covered by one full cycle, two steps, in metres.
    pub fn stride_length(&self, profile: &LocomotionProfile, gait: &Gait) -> f32 {
        self.speed / self.cadence(profile, gait)
    }

    /// Cycles per second.
    pub fn cadence(&self, profile: &LocomotionProfile, gait: &Gait) -> f32 {
        match gait {
            Gait::Stride(stride) => {
                table(&stride.cadence, self.speed) * (1. + profile.lateral_cadence * self.lateral())
            }
            Gait::Crawl(crawl) => crawl.cadence,
        }
    }

    /// How much of the travel is sideways to the hips, from 0 to 1.
    pub fn lateral(&self) -> f32 {
        (off_facing(self.heading) - self.turn).sin().abs()
    }

    fn turn_target(&self, profile: &LocomotionProfile) -> f32 {
        let hips = &profile.hips;
        let off = off_facing(self.heading);
        let off = if self.backward { wrap(off - PI) } else { off };
        // Standing still, the hips face ahead.
        let moving = (self.speed / hips.full_turn_speed).min(1.);
        let limit = hips.max_turn_degrees.to_radians();
        -(off * hips.turn_share).clamp(-limit, limit) * moving
    }
}

/// Travel angle off the facing, in radians: 0 ahead, +π/2 to the right.
fn off_facing(heading: Vec2) -> f32 {
    heading.x.atan2(-heading.y)
}

fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(2. * PI) - PI
}

/// The share of a gap an exponential ease closes in `seconds`.
fn ease(seconds: f32, time: f32) -> f32 {
    1. - (-seconds / time).exp()
}

/// The table's value at `speed`: straight lines between its points, held
/// beyond both ends. Tables are checked to have a point.
pub fn table(points: &SpeedTable, speed: f32) -> f32 {
    let Some(&[last_speed, last]) = points.last() else {
        return 0.;
    };
    if speed >= last_speed {
        return last;
    }
    points
        .windows(2)
        .find(|pair| speed < pair[1][0])
        .map_or(points[0][1], |pair| {
            let [[x0, y0], [x1, y1]] = [pair[0], pair[1]];
            let share = ((speed - x0) / (x1 - x0)).max(0.);
            y0 + (y1 - y0) * share
        })
}

//! Procedural locomotion: a biped figure that walks, runs, crouches,
//! crawls and jumps from a character's movement, tuned entirely by data.
//!
//! A document of the registered kind `steelgum.locomotion-profile`
//! ([`LocomotionProfile`]), listed in `steelgum.json` `data_documents`,
//! holds the rest figure, a gait per character stance, the foot roll, the
//! head look, fixed postures for motion phases such as a jump, and the
//! blend time between them. [`Locomotion`] is the per-character state:
//! each tick it reads the character motor's velocity, facing, stance and
//! motion phase ([`LocomotionInput::from_motor`]), advances its cycle and
//! poses a [`Figure`] in the character's own space. A rig map
//! ([`crate::animation::retarget`]) then turns the figure into any
//! skeleton's joints, and [`crate::animation::ik::conform`] fits its feet
//! to uneven ground.
//!
//! Nothing here depends on a renderer or on physics, so the same poses
//! come out of a running game, a baked clip and a test.

use glam::{Vec2, Vec3};

use super::figure::{Figure, Side};
use super::ik::Leg;
use crate::character::{CharacterMotor, MotionPhase};

mod bake;
mod checks;
mod crawl;
mod cycle;
mod profile;
mod stride;
mod upright;

pub use bake::{BakeRequest, bake};
pub use checks::check_character;
pub use cycle::{Cycle, table};
pub use profile::{
    Arms, Crawl, CrawlReach, Easing, Gait, HeadLook, Hips, LOCOMOTION_PROFILE_KIND,
    LocomotionProfile, MAX_GAITS, MAX_TABLE_POINTS, PhasePosture, PointOffset, Posture, RestFigure,
    SpeedTable, StanceGait, Steady, Stride, Sway, Torso,
};

/// What a character is doing this tick, as locomotion reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocomotionInput<'a> {
    /// World `[x, y, z]` metres per second.
    pub velocity: [f32; 3],
    /// The body's facing, in degrees about +Y: 0 faces -Z, 90 faces -X.
    pub yaw_degrees: f32,
    /// The character profile's stance ID.
    pub stance: &'a str,
    pub phase: MotionPhase,
    /// The head's turn and nod on the body, `[yaw, pitch]` in degrees.
    pub head_degrees: [f32; 2],
    /// Whether the body steadies a held item, such as at the aim, which
    /// quiets the pelvis and the lean.
    pub steady: bool,
}

impl<'a> LocomotionInput<'a> {
    /// The motor's velocity, facing, stance, phase and head turn. The
    /// steadiness comes from what the body holds, so it starts off.
    pub fn from_motor(motor: &'a CharacterMotor) -> Self {
        Self {
            velocity: motor.velocity(),
            yaw_degrees: motor.yaw_degrees(),
            stance: motor.stance(),
            phase: motor.phase(),
            head_degrees: motor.head_degrees(),
            steady: false,
        }
    }
}

/// What a character's figure shows: a stance's gait, or a phase's posture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Gait { stance: String },
    Posture { id: String },
}

/// The change between two sources, as a state machine.
#[derive(Clone, Debug, PartialEq)]
enum Blend {
    /// Showing one source.
    Settled,
    /// Blending from the figure shown when the source changed.
    From { figure: Box<Figure>, elapsed: f32 },
}

/// A character's locomotion state: its cycle, what it shows and the blend
/// between sources.
#[derive(Clone, Debug, PartialEq)]
pub struct Locomotion {
    cycle: Cycle,
    source: Option<Source>,
    blend: Blend,
    shown: Option<Figure>,
}

impl Default for Locomotion {
    fn default() -> Self {
        Self::new()
    }
}

/// A character's stance has no gait in its locomotion profile.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error(
    "the locomotion profile has no gait for the stance {stance:?}; add one to its stances, or check it against the character profile with check_character"
)]
pub struct NoGait {
    pub stance: String,
}

impl Locomotion {
    pub fn new() -> Self {
        Self {
            cycle: Cycle::default(),
            source: None,
            blend: Blend::Settled,
            shown: None,
        }
    }

    pub fn cycle(&self) -> &Cycle {
        &self.cycle
    }

    /// The source shown now, once the first tick has posed one.
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// Whether the figure is blending from an earlier source.
    pub fn blending(&self) -> bool {
        matches!(self.blend, Blend::From { .. })
    }

    /// Advances by `seconds` and poses the figure in the character's own
    /// space, feet on flat ground at the origin, facing -Z.
    pub fn advance(
        &mut self,
        profile: &LocomotionProfile,
        input: &LocomotionInput<'_>,
        seconds: f32,
    ) -> Result<Figure, NoGait> {
        let gait = profile.gait(input.stance).ok_or_else(|| NoGait {
            stance: input.stance.to_owned(),
        })?;
        let [x, _, z] = input.velocity;
        let yaw = input.yaw_degrees.to_radians();
        self.cycle
            .advance(profile, gait, Vec2::new(x, z), yaw, seconds);
        let (source, target) = match profile.phase_posture(input.phase) {
            Some(posture) => (
                Source::Posture {
                    id: posture.id.clone(),
                },
                posture_figure(profile, posture),
            ),
            None => (
                Source::Gait {
                    stance: input.stance.to_owned(),
                },
                gait_figure(profile, gait, &self.cycle, input.steady),
            ),
        };
        self.change_source(source, seconds);
        let mut figure = match &mut self.blend {
            Blend::Settled => target,
            Blend::From { figure, elapsed } => {
                *elapsed += seconds;
                let share = (*elapsed / profile.blend_seconds).min(1.);
                let blended = figure.lerp(&target, super::ik::smooth(share));
                if share >= 1. {
                    self.blend = Blend::Settled;
                }
                blended
            }
        };
        look(&mut figure, profile, input.head_degrees);
        self.shown = Some(figure);
        Ok(figure)
    }

    fn change_source(&mut self, source: Source, seconds: f32) {
        let changed = self.source.as_ref().is_some_and(|shown| *shown != source);
        if changed && let Some(shown) = self.shown {
            // The blend starts from the head-turned figure last shown, less
            // this tick, so the first blended frame equals the last shown.
            self.blend = Blend::From {
                figure: Box::new(shown),
                elapsed: -seconds,
            };
        }
        self.source = Some(source);
    }
}

/// A locomotion profile by its `data_documents` ID or project path,
/// loaded and checked.
pub fn load_profile(root: &std::path::Path, name: &str) -> Result<LocomotionProfile, String> {
    super::load_document(root, name)
}

/// The profile's rest figure.
pub fn rest_figure(rest: &RestFigure) -> Figure {
    let points = [
        rest.pelvis,
        rest.lower_spine,
        rest.chest,
        rest.neck,
        rest.head,
        rest.shoulder_left,
        rest.elbow_left,
        rest.wrist_left,
        rest.shoulder_right,
        rest.elbow_right,
        rest.wrist_right,
        rest.hip_left,
        rest.knee_left,
        rest.ankle_left,
        rest.hip_right,
        rest.knee_right,
        rest.ankle_right,
    ];
    Figure {
        points: points.map(Vec3::from_array),
    }
}

/// The legs' lengths and rest shin lean, for [`crate::animation::ik::conform`].
pub fn legs(profile: &LocomotionProfile) -> [Leg; 2] {
    let rest = rest_figure(&profile.figure);
    Side::BOTH.map(|side| Leg::of(&rest, side))
}

/// A stance's gait posed at a cycle.
pub fn gait_figure(
    profile: &LocomotionProfile,
    gait: &Gait,
    cycle: &Cycle,
    steady: bool,
) -> Figure {
    let rest = rest_figure(&profile.figure);
    match gait {
        Gait::Stride(stride) => upright::pose(profile, gait, stride, cycle, &rest, steady),
        Gait::Crawl(crawl) => crawl::pose(crawl, cycle, &rest),
    }
}

/// A posture: the rest figure with its offsets.
pub fn posture_figure(profile: &LocomotionProfile, posture: &Posture) -> Figure {
    let mut figure = rest_figure(&profile.figure);
    for offset in &posture.offsets {
        figure[offset.point] += Vec3::from_array(offset.offset);
    }
    figure
}

/// Swings the head point round the neck by the head's turn and nod.
fn look(figure: &mut Figure, profile: &LocomotionProfile, [yaw, pitch]: [f32; 2]) {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let head = &profile.head;
    let point = &mut figure[super::figure::FigurePoint::Head];
    point.x -= yaw.sin() * head.turn_metres;
    point.z -= (yaw.cos() - 1.) * head.turn_metres;
    point.y += pitch.sin() * head.nod_metres;
}

#[cfg(test)]
mod bake_tests;
#[cfg(test)]
mod pose_tests;
#[cfg(test)]
mod tests;

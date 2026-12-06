//! Baking a steady gait or a posture into a clip, so viewers, strips and
//! renders show locomotion through the same path as any other clip.

use glam::{Vec2, Vec3};
use schemars::JsonSchema;
use serde::Deserialize;
use steelgum_platform::error_chain::ErrorChain;

use super::cycle::Cycle;
use super::profile::LocomotionProfile;
use super::{NoGait, gait_figure, posture_figure};
use crate::animation::figure::{Figure, turn};
use crate::animation::hold::{HoldRequest, hold};
use crate::animation::retarget::{Detail, RigSolver};
use crate::animation::{
    AnimationError, Clip, ClipBuilder, Placement, Transform, WorldAttachment, WorldFrame, invalid,
};

/// The most frames one bake may hold.
const MAX_FRAMES: usize = 4096;

/// What to bake.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BakeRequest {
    /// A stance's gait at a steady speed and heading, from heel strike.
    Gait {
        /// The character profile's stance ID.
        stance: String,
        /// Ground speed, in metres per second.
        #[schemars(range(min = 0, max = 100))]
        speed: f32,
        /// The travel's direction off the facing, in degrees: 0 ahead, 90
        /// to the right, 180 backward.
        #[schemars(range(min = -360, max = 360))]
        heading_degrees: f32,
        /// Whether the body steadies a held item.
        steady: bool,
        /// How many gait cycles to bake.
        #[schemars(range(min = 0.05, max = 100))]
        cycles: f32,
        #[schemars(range(min = 1, max = 240))]
        fps: f32,
    },
    /// A fixed posture, held for `seconds`.
    Posture {
        id: String,
        #[schemars(range(min = 0.05, max = 100))]
        seconds: f32,
    },
}

/// Bakes `request` on the solver's skeleton. A gait's root motion travels
/// at its speed along its heading.
/// With `held`, the body holds an item through the gait or posture, and the
/// item's model, when it names one, rides along as an attachment.
pub fn bake(
    profile: &LocomotionProfile,
    solver: &RigSolver,
    request: &BakeRequest,
    held: Option<&HoldRequest<'_>>,
) -> Result<Clip, AnimationError> {
    match request {
        BakeRequest::Gait {
            stance,
            speed,
            heading_degrees,
            steady,
            cycles,
            fps,
        } => {
            let gait = profile.gait(stance).ok_or_else(|| {
                invalid(
                    NoGait {
                        stance: stance.clone(),
                    }
                    .to_string(),
                )
            })?;
            let heading = turn(Vec3::NEG_Z, -heading_degrees.to_radians());
            let heading = Vec2::new(heading.x, heading.z);
            let start = Cycle::steady(profile, gait, 0., *speed, heading);
            let duration = cycles / start.cadence(profile, gait);
            let mut builder = ClipBuilder::new(solver.skeleton(), format!("{stance}-gait"));
            for time in frame_times(duration, *fps)? {
                let distance = speed * time;
                let cycle = Cycle::steady(profile, gait, distance, *speed, heading);
                let figure = gait_figure(profile, gait, &cycle, *steady);
                let travel = Vec3::new(heading.x, 0., heading.y) * distance;
                push(&mut builder, solver, profile, figure, time, travel, held)?;
            }
            builder.finish()
        }
        BakeRequest::Posture { id, seconds } => {
            let posture = profile
                .posture(id)
                .ok_or_else(|| invalid(format!("the locomotion profile has no posture {id:?}")))?;
            let figure = posture_figure(profile, posture);
            let mut builder = ClipBuilder::new(solver.skeleton(), id.clone());
            for time in [0., *seconds] {
                push(
                    &mut builder,
                    solver,
                    profile,
                    figure,
                    time,
                    Vec3::ZERO,
                    held,
                )?;
            }
            builder.finish()
        }
    }
}

fn push(
    builder: &mut ClipBuilder<'_>,
    solver: &RigSolver,
    profile: &LocomotionProfile,
    mut figure: Figure,
    time: f32,
    travel: Vec3,
    held: Option<&HoldRequest<'_>>,
) -> Result<(), AnimationError> {
    let (detail, attachments) = match held {
        Some(request) => {
            let held = hold(&mut figure, request)
                .map_err(|error| invalid(format!("{}", ErrorChain(&error))))?;
            let attachments = request
                .item
                .model
                .iter()
                .map(|model| WorldAttachment {
                    name: request.item.id.clone(),
                    asset: model.clone(),
                    parent: None,
                    placement: Placement::Character(Transform::from_matrix(
                        solver.model_matrix(held.item.into()),
                    )),
                })
                .collect();
            (held.detail, attachments)
        }
        None => (Detail::open(), Vec::new()),
    };
    let world = solver.world(&figure, &profile.feet, &detail);
    let joints = solver
        .skeleton()
        .joints()
        .iter()
        .zip(world)
        .map(|(joint, matrix)| (joint.name.clone(), Transform::from_matrix(matrix)))
        .collect();
    builder.push_world_frame(WorldFrame {
        time,
        root: Transform {
            translation: solver.model_direction(travel),
            ..Transform::IDENTITY
        },
        joints,
        attachments,
    })?;
    Ok(())
}

/// Times from 0 to `duration` at `fps`, both ends included.
fn frame_times(duration: f32, fps: f32) -> Result<Vec<f32>, AnimationError> {
    if !(duration.is_finite() && duration > 0. && fps.is_finite() && fps > 0.) {
        return Err(invalid(format!(
            "a bake needs a positive length and frame rate, not {duration} s at {fps} frames a second"
        )));
    }
    let count = (duration * fps).ceil() as usize;
    if count > MAX_FRAMES {
        return Err(invalid(format!(
            "a bake of {duration} s at {fps} frames a second has {count} frames; the most is {MAX_FRAMES}"
        )));
    }
    // Every frame before the last is strictly earlier than `duration`.
    let mut times: Vec<f32> = (0..count).map(|frame| frame as f32 / fps).collect();
    times.push(duration);
    Ok(times)
}

//! What changes the camera input: game requests and capture shots.

use bevy::prelude::*;
use steelgum::camera::{MAGNIFICATION, OrbitView, RigView};
use steelgum_platform::error_chain::ErrorChain;

use super::{ActiveCamera, CameraRequest};
use crate::runner::capture::ShotStage;

/// While a capture shot is placed, show it through its rig, or the
/// default rig, settled at once on its first frame.
pub(super) fn stage_rig(stage: Option<Res<ShotStage>>, mut active: ResMut<ActiveCamera>) {
    let Some(stage) = stage else {
        return;
    };
    if !stage.placing() {
        return;
    }
    // The shot list was checked against the profile's rigs before the run.
    let rig = match &stage.shot.rig {
        Some(rig) => rig.clone(),
        None => active.runtime.profile().default_rig.clone(),
    };
    use_rig(&mut active, &rig);
    if let Some(view) = &stage.shot.rig_orbit {
        match orbit_problem(&active, view) {
            None => active.input.orbit = Some(*view),
            Some(problem) => {
                if stage.starting() {
                    steelgum_platform::log::error(format_args!(
                        "Steelgum runner: shot {:?} rig_orbit: {problem}",
                        stage.shot.name
                    ));
                }
            }
        }
    }
    if stage.starting() {
        active.runtime.settle();
    }
}

/// Switch to `rig`. Leaving a rig drops its orbit view, which belongs to
/// the rig it was asked of.
fn use_rig(active: &mut ActiveCamera, rig: &str) {
    if active.input.rig != rig {
        active.input.rig = rig.to_owned();
        active.input.orbit = None;
    }
}

/// Why the active rig cannot show `view`, or `None` when it can.
fn orbit_problem(active: &ActiveCamera, view: &OrbitView) -> Option<String> {
    if !view.is_finite() {
        return Some(format!("{view:?} needs finite numbers"));
    }
    match active.active_rig() {
        Ok(rig) if matches!(rig.view, RigView::Orbit(_)) => None,
        Ok(rig) => Some(format!("camera rig {:?} is not an orbit", rig.id)),
        Err(error) => Some(ErrorChain(&error).to_string()),
    }
}

pub(super) fn apply_requests(
    mut requests: MessageReader<CameraRequest>,
    mut active: ResMut<ActiveCamera>,
) {
    for request in requests.read() {
        match request {
            CameraRequest::UseRig(rig) => match active.runtime.profile().rig_index(rig) {
                Ok(_) => use_rig(&mut active, rig),
                Err(error) => steelgum_platform::log::error(format_args!(
                    "Steelgum runner: the game asked for a camera rig: {}",
                    ErrorChain(&error)
                )),
            },
            CameraRequest::UseMode(mode) => active.input.mode = *mode,
            CameraRequest::LensMagnification {
                lens,
                magnification,
            } => match magnification_problem(&active, lens, *magnification) {
                None => {
                    active.magnifications.insert(lens.clone(), *magnification);
                }
                Some(problem) => steelgum_platform::log::error(format_args!(
                    "Steelgum runner: the game asked for a lens magnification: {problem}"
                )),
            },
            CameraRequest::Orbit(view) => match orbit_problem(&active, view) {
                None => active.input.orbit = Some(*view),
                Some(problem) => steelgum_platform::log::error(format_args!(
                    "Steelgum runner: the game asked for an orbit view: {problem}"
                )),
            },
        }
    }
}

/// Why `lens` cannot enlarge `magnification` times, or `None` when it can.
fn magnification_problem(active: &ActiveCamera, lens: &str, magnification: f32) -> Option<String> {
    let lenses = &active.runtime.profile().lenses;
    if !lenses.iter().any(|known| known.id == lens) {
        let known: Vec<_> = lenses.iter().map(|known| known.id.as_str()).collect();
        return Some(format!(
            "there is no lens {lens:?}; the camera profile has {}",
            if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            }
        ));
    }
    if !MAGNIFICATION.contains(&magnification) {
        return Some(format!(
            "{magnification} is outside {} to {}",
            MAGNIFICATION.start(),
            MAGNIFICATION.end()
        ));
    }
    None
}

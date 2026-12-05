//! What changes the camera input: game requests and capture shots.

use bevy::prelude::*;
use steelgum::error_chain::ErrorChain;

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
    active.input.rig = match &stage.shot.rig {
        Some(rig) => rig.clone(),
        None => active.runtime.profile().default_rig.clone(),
    };
    if stage.starting() {
        active.runtime.settle();
    }
}

pub(super) fn apply_requests(
    mut requests: MessageReader<CameraRequest>,
    mut active: ResMut<ActiveCamera>,
) {
    for request in requests.read() {
        match request {
            CameraRequest::UseRig(rig) => match active.runtime.profile().rig_index(rig) {
                Ok(_) => active.input.rig.clone_from(rig),
                Err(error) => steelgum::log::error(format_args!(
                    "Steelgum runner: the game asked for a camera rig: {}",
                    ErrorChain(&error)
                )),
            },
            CameraRequest::UseMode(mode) => active.input.mode = *mode,
        }
    }
}

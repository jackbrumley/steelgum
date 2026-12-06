//! The far clipping plane of the rig camera and its lens cameras: the
//! displayed scene's `rendering.scenes` `far_clip`
//! (`steelgum::rendering::game_far_clip`), so a game never sets a camera
//! projection itself. It follows the scene the game displays, so a room
//! change or a reloaded scene applies its own. Near planes stay with the
//! rig and the lens that author them.

use bevy::prelude::*;
use steelgum::rendering::{DEFAULT_FAR_CLIP, game_far_clip};

use super::RigCamera;
use super::lens::LensCamera;
use crate::runner::session::Session;
use crate::scene::DisplayedScene;

/// The cameras that draw the game's scene: the rig camera and the lenses.
type SceneCameras = Or<(With<RigCamera>, With<LensCamera>)>;

/// Give the rig and lens cameras the displayed scene's far clip. Without a
/// displayed scene they keep [`DEFAULT_FAR_CLIP`]. A camera already at the
/// right distance is left unchanged, so its projection is not rebuilt.
pub(super) fn clip_far(
    session: Option<Res<Session>>,
    displayed: Option<Res<DisplayedScene>>,
    mut cameras: Query<&mut Projection, SceneCameras>,
) {
    let rendering = session
        .as_ref()
        .and_then(|session| session.project())
        .and_then(|project| project.manifest.rendering.as_deref());
    let far = match &displayed {
        Some(displayed) => game_far_clip(rendering, displayed.scene().uuid()),
        None => DEFAULT_FAR_CLIP,
    };
    for mut projection in &mut cameras {
        let Projection::Perspective(perspective) = projection.bypass_change_detection() else {
            continue;
        };
        if perspective.far != far {
            perspective.far = far;
            projection.set_changed();
        }
    }
}

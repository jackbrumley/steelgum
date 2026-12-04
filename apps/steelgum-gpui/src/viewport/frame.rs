//! Scene and camera data supplied to the Bevy viewport and scene exports.
use steelgum::SceneObject;
use steelgum::environment::{self, Lighting};

use super::{
    View,
    camera::{CameraFrame, Orbit},
};

pub(super) struct FrameInput<'a> {
    view: &'a View,
    pub camera: CameraFrame,
    pub size: [u32; 2],
    pub environment: Lighting,
}

impl<'a> FrameInput<'a> {
    pub fn new(view: &'a View, orbit: Orbit, size: [u32; 2]) -> Self {
        Self {
            view,
            camera: CameraFrame::from_view(view, orbit, size),
            size,
            environment: effective_environment(view),
        }
    }

    pub fn visible_objects(&self) -> impl Iterator<Item = &'a SceneObject> + '_ {
        self.view
            .scene()
            .objects()
            .iter()
            .filter(|object| self.view.displays_object(&object.id))
    }

    pub fn flat_lighting(&self) -> bool {
        self.view.quality.flat_lighting
    }
}

/// The lighting the game draws this scene with, at the view's clock.
pub(super) fn effective_environment(view: &View) -> Lighting {
    environment::resolve(
        view.scene().environment(),
        view.rendering.as_deref(),
        view.scene_rendering().map(|scene| scene.scene.as_path()),
        view.clock,
    )
}

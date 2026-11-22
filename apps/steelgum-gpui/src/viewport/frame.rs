//! Scene and camera data supplied to the Bevy viewport and scene exports.
use steelgum::{SceneObject, rendering::RenderEnvironment};

use super::{
    View,
    camera::{CameraFrame, Orbit},
};

const EDITOR_LIGHTING: RenderEnvironment = RenderEnvironment {
    background: [14, 22, 30],
    sun_color: [255; 3],
    ambient_brightness: 120.,
    sun_illuminance: 9_000.,
    sun_from: [-4., 9., 5.],
    sun_shadows: true,
};

pub(super) struct FrameInput<'a> {
    view: &'a View,
    pub camera: CameraFrame,
    pub size: [u32; 2],
    pub environment: RenderEnvironment,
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

pub(super) fn effective_environment(view: &View) -> RenderEnvironment {
    view.environment.unwrap_or_else(|| {
        view.rendering
            .as_ref()
            .map_or(EDITOR_LIGHTING, |profile| profile.environment)
    })
}

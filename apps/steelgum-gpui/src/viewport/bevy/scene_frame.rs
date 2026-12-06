//! What the scene viewport asks its render thread to draw.

use std::sync::Arc;

use super::worker::{Frame, Request, Worker};
use super::{Orbit, Renderer, View};

pub(super) type SceneWorker = Worker<Renderer>;
pub(super) type SceneFrame = Frame<FrameRequest>;

#[derive(Clone)]
pub(super) struct FrameRequest {
    pub view: View,
    pub viewport_size: [u32; 2],
    pub orbit: Orbit,
}

impl Request for FrameRequest {
    fn render_size(&self) -> [u32; 2] {
        self.view
            .quality
            .render_scale
            .target_size(self.viewport_size)
    }

    fn same_frame(&self, other: &Self) -> bool {
        self.viewport_size == other.viewport_size
            && self.orbit == other.orbit
            && self.view.same_transform_context(&other.view)
            && self.view.same_rendering(&other.view)
            && self.view.clock == other.view.clock
            && self.view.quality == other.view.quality
            && self.view.preview == other.view.preview
            && self.view.active_handle == other.view.active_handle
            && self.view.event_position == other.view.event_position
            && self.view.covered_right == other.view.covered_right
    }
}

pub(super) fn visible_request<'a>(
    frame: &'a Option<Arc<SceneFrame>>,
    view: &View,
    size: [u32; 2],
) -> Option<&'a FrameRequest> {
    let displayed = &frame.as_ref()?.request;
    (displayed.viewport_size == size
        && Arc::ptr_eq(&displayed.view.review, &view.review)
        && displayed.view.same_rendering(view)
        && displayed.view.quality.hide_editor_overlays == view.quality.hide_editor_overlays
        && displayed.view.before == view.before
        && displayed.view.top_down == view.top_down
        && displayed.view.focus == view.focus
        && displayed.view.covered_right == view.covered_right)
        .then_some(displayed)
}

/// Whether a drawn view shows what `expected` asks for.
pub(super) fn shows(displayed: &View, expected: &View) -> bool {
    displayed.same_transform_context(expected)
        && displayed.same_rendering(expected)
        && displayed.clock == expected.clock
        && displayed.quality == expected.quality
        && displayed.event_position == expected.event_position
        && displayed.covered_right == expected.covered_right
        && displayed.preview.is_none()
}

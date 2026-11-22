use gpui_interop::{SurfaceButton, SurfacePoint};

#[derive(Clone, Copy)]
pub(super) struct Drag {
    pub(super) button: SurfaceButton,
    pub(super) motion: DragMotion,
    pub(super) start: SurfacePoint,
    pub(super) last: SurfacePoint,
    pub(super) moved: bool,
}

#[derive(Clone, Copy)]
pub(super) enum DragMotion {
    Orbit,
    Look,
    Pan(f32),
    None,
}

impl Drag {
    pub(super) fn exceeds_click_threshold(self, position: SurfacePoint, scale: f32) -> bool {
        (position.x - self.start.x).hypot(position.y - self.start.y) >= 4. * scale
    }
}

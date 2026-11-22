use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::{Result, anyhow};
use bevy::prelude::{Vec2, Vec3};
use gpui::{AnyElement, Context, Corners, FocusHandle, div, gpu_canvas, prelude::*};
use gpui_interop::{
    SurfaceButton, SurfaceEvent, SurfaceInput, SurfacePoint, SurfaceScroll, surface_input,
};

use super::{
    Orbit,
    camera::{pick_object, pick_surface},
    drag::{Drag, DragMotion},
    gizmo,
    worker::{Frame, FrameRequest, Worker, visible_request},
};
use crate::settings::ViewportSettings;
use crate::ui::tokens::{ERROR, SPACE_4, VIEWPORT_SURFACE};
use crate::viewport::{PendingScreenshot, PendingTransform, TransformPreview, View, ViewportEvent};
use crate::viewport::{camera::Inspection, navigation::NavigationInput};

#[cfg(all(test, target_os = "linux"))]
type SurfaceBounds = (gpui::Bounds<gpui::Pixels>, f32);

#[derive(Default)]
pub(in crate::viewport) struct Surface {
    worker: Rc<RefCell<Option<Worker>>>,
    #[cfg(target_os = "linux")]
    godot: Rc<crate::viewport::godot::Preview>,
    paused: Rc<Cell<bool>>,
    presented: Rc<RefCell<Option<Arc<Frame>>>>,
    notifications: Notifications,
    orbit: Rc<Cell<Orbit>>,
    navigation: NavigationInput,
    drag: Rc<Cell<Option<Drag>>>,
    error: Rc<RefCell<Option<String>>>,
    handle_drag: Rc<RefCell<Option<(View, gizmo::Gesture)>>>,
    preview: Rc<Cell<Option<TransformPreview>>>,
    pending_transform: PendingTransform,
    pointer: Rc<Cell<Option<SurfacePoint>>>,
    #[cfg(all(test, target_os = "linux"))]
    bounds: Rc<Cell<Option<SurfaceBounds>>>,
}

struct Notifications {
    ready: async_channel::Sender<()>,
    updates: async_channel::Receiver<()>,
}

impl Default for Notifications {
    fn default() -> Self {
        let (ready, updates) = async_channel::bounded(1);
        Self { ready, updates }
    }
}

impl Surface {
    pub fn set_paused(&self, paused: bool) {
        self.paused.set(paused);
        if paused {
            set_inspection_zoom(&self.orbit, None);
            self.navigation.stop();
            self.drag.set(None);
            self.handle_drag.borrow_mut().take();
            self.preview.set(None);
            self.pointer.set(None);
            if let Some(worker) = self.worker.borrow_mut().as_mut() {
                worker.discard_pending();
            }
        }
    }

    pub fn observe<T: 'static>(&self, cx: &mut Context<T>) {
        let updates = self.notifications.updates.clone();
        cx.spawn(async move |owner, cx| {
            while updates.recv().await.is_ok() {
                if owner.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn observe_window<T: 'static>(
        &self,
        focus: &FocusHandle,
        window: &mut gpui::Window,
        cx: &mut Context<T>,
    ) {
        #[cfg(target_os = "linux")]
        self.navigation.observe_window(window, cx);
        let navigation = self.navigation.clone();
        cx.on_blur(focus, window, move |_, _, _| navigation.cancel())
            .detach();
        let orbit = self.orbit.clone();
        let navigation = self.navigation.clone();
        cx.observe_window_activation(window, move |_, window, cx| {
            if !window.is_window_active() {
                navigation.cancel();
                if set_inspection_zoom(&orbit, None) {
                    cx.notify();
                }
            }
        })
        .detach();
    }

    pub fn capture(&self, expected: &View) -> Result<PendingScreenshot> {
        anyhow::ensure!(!self.paused.get(), "The scene preview is paused");
        let worker = self.worker.borrow();
        let worker = worker
            .as_ref()
            .ok_or_else(|| anyhow!("The viewport has not rendered yet."))?;
        let frame = self
            .presented
            .borrow()
            .clone()
            .ok_or_else(|| anyhow!("No scene has been drawn yet."))?;
        let displayed = &frame.request.view;
        anyhow::ensure!(
            displayed.same_transform_context(expected)
                && displayed.same_rendering(expected)
                && displayed.environment == expected.environment
                && displayed.quality == expected.quality
                && displayed.event_position == expected.event_position
                && displayed.preview.is_none(),
            "The viewport is changing. Try copying after the scene appears."
        );
        Ok(worker.capture(frame))
    }

    pub fn capture_framed(&self, view: &View) -> Result<PendingScreenshot> {
        anyhow::ensure!(!self.paused.get(), "The scene preview is paused");
        let worker = self.worker.borrow();
        let worker = worker
            .as_ref()
            .ok_or_else(|| anyhow!("The viewport has not rendered yet."))?;
        let viewport_size = self
            .presented
            .borrow()
            .as_ref()
            .ok_or_else(|| anyhow!("No scene has been drawn yet."))?
            .request
            .viewport_size;
        worker.capture_framed(FrameRequest {
            view: view.clone(),
            viewport_size,
            orbit: Orbit::default(),
        })
    }

    pub fn rendered_frames(&self) -> u64 {
        self.worker.borrow().as_ref().map_or(0, Worker::frames)
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn frame_pending(&self) -> Result<bool> {
        let worker = self.worker.borrow();
        let error = self
            .error
            .borrow()
            .clone()
            .or_else(|| worker.as_ref().and_then(Worker::error));
        if let Some(error) = error {
            anyhow::bail!("{error}");
        }
        Ok(worker
            .as_ref()
            .is_none_or(|worker| worker.waiting_for(self.presented.borrow().as_deref())))
    }

    #[cfg(all(test, target_os = "linux"))]
    pub fn displayed_camera_position(&self) -> Option<[f32; 3]> {
        let presented = self.presented.borrow();
        let request = &presented.as_ref()?.request;
        Some(
            super::camera::camera_position(&request.view, request.orbit, request.viewport_size)
                .to_array(),
        )
    }

    pub fn reset_pan(&self) {
        let mut orbit = self.orbit.get();
        orbit.reset_pan();
        self.orbit.set(orbit);
    }

    pub fn frame_scene(&self, view: &View) {
        self.orbit.set(Orbit::framed(view));
    }

    pub fn go_to_scene_start(&self, position: [f32; 3], yaw: f32, pitch: f32) {
        self.orbit.set(Orbit::at_scene_start(position, yaw, pitch));
    }

    pub fn external_snapshot(&self, view: &View) -> crate::viewport::external::Snapshot {
        crate::viewport::external::snapshot(view, self.orbit.get())
    }

    pub fn target(&self, view: &View) -> [f32; 3] {
        self.orbit.get().target(view).to_array()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn viewport_pointer(
        &self,
        object: Option<&str>,
    ) -> Option<gpui::Point<gpui::Pixels>> {
        let (bounds, scale) = self.bounds.get()?;
        let Some(id) = object else {
            return Some(bounds.origin + gpui::point(gpui::px(12.), gpui::px(14.)));
        };
        let presented = self.presented.borrow();
        let frame = presented.as_ref()?;
        let view = &frame.request.view;
        let object = view.scene().object(id)?;
        let mut center = bevy::prelude::Vec3::from_array(object.center);
        center.y += object.size[1] * 0.5;
        let point = super::camera::project(
            view,
            frame.request.orbit,
            physical_size(bounds.size, scale),
            center,
        )? / scale;
        Some(bounds.origin + gpui::point(gpui::px(point.x), gpui::px(point.y)))
    }

    pub fn element(
        &self,
        view: View,
        focus: &FocusHandle,
        settings: ViewportSettings,
        select: impl Fn(ViewportEvent) + 'static,
    ) -> AnyElement {
        use crate::settings::PreviewRenderer;
        let software = view.renderer != PreviewRenderer::Bevy;
        #[cfg(target_os = "linux")]
        let godot = (view.renderer == PreviewRenderer::Godot).then(|| Rc::clone(&self.godot));
        #[cfg(target_os = "linux")]
        if godot.is_none() {
            self.godot.stop();
        }
        let worker = self.worker.clone();
        let error = self.error.clone();
        let orbit = self.orbit.clone();
        let ready = self.notifications.ready.clone();
        let presented = self.presented.clone();
        let input_view = view.clone();
        let top_down = view.top_down;
        if top_down {
            set_inspection_zoom(&orbit, None);
        }
        self.navigation.configure(top_down, settings.movement_speed);
        let size = Rc::new(Cell::new([1, 1]));
        self.navigation
            .configure_collision(&view, &size, settings.camera_collision);
        let surface_size = size.clone();
        let preview = self.preview.clone();
        let handle_drag = self.handle_drag.clone();
        let pending = self.pending_transform.clone();
        let pointer = self.pointer.clone();
        #[cfg(all(test, target_os = "linux"))]
        let bounds_storage = self.bounds.clone();
        let paused = self.paused.clone();
        let canvas = if software {
            let record = move |bounds: gpui::Bounds<gpui::Pixels>, scale| {
                surface_size.set(physical_size(bounds.size, scale));
                #[cfg(all(test, target_os = "linux"))]
                bounds_storage.set(Some((bounds, scale)));
            };
            #[cfg(target_os = "linux")]
            if let Some(godot) = &godot {
                godot.element(view, orbit.clone(), paused, ready, record)
            } else {
                crate::viewport::software::element(view, orbit.clone(), record)
            }
            #[cfg(not(target_os = "linux"))]
            crate::viewport::software::element(view, orbit.clone(), record)
        } else {
            gpu_canvas(move |gpu| {
                if paused.get() || error.borrow().is_some() {
                    return;
                }
                let pixels = gpu.bounds().size;
                let scale = gpu.scale_factor();
                #[cfg(all(test, target_os = "linux"))]
                bounds_storage.set(Some((gpu.bounds(), scale)));
                let size = physical_size(pixels, scale);
                surface_size.set(size);
                let mut frame = view.clone();
                let mut worker = worker.borrow_mut();
                let gesture = handle_drag.borrow();
                if let Some((_, gesture)) = gesture
                    .as_ref()
                    .filter(|(start, _)| start.same_transform_context(&frame))
                {
                    frame.preview = preview.get();
                    frame.active_handle = Some(gesture.handle());
                } else {
                    frame.preview = pending.for_frame(&frame);
                    if frame.preview.is_none() {
                        frame.active_handle = pointer.get().and_then(|position| {
                            let previous = presented.borrow().as_ref().and_then(|shown| {
                                let displayed = &shown.request;
                                (displayed.orbit == orbit.get()
                                    && displayed.viewport_size == size
                                    && displayed.view.preview.is_none()
                                    && displayed.view.same_transform_context(&frame))
                                .then_some(displayed.view.active_handle)
                                .flatten()
                            });
                            gizmo::hovered_handle(
                                &frame,
                                orbit.get(),
                                size,
                                position,
                                scale,
                                previous,
                            )
                        });
                    }
                }
                let worker = match &mut *worker {
                    Some(worker) => worker,
                    slot @ None => match Worker::start(gpu, ready.clone()) {
                        Ok(worker) => slot.insert(worker),
                        Err(failure) => {
                            let message = format!("Viewport could not start: {failure:#}");
                            eprintln!("{message}");
                            *error.borrow_mut() = Some(message);
                            let _ = ready.try_send(());
                            return;
                        }
                    },
                };
                worker.request(FrameRequest {
                    view: frame,
                    viewport_size: size,
                    orbit: orbit.get(),
                });
                if let Some(frame) = worker.latest() {
                    gpu.paint_texture(frame.image.handle.clone(), Corners::default(), 1.0, false);
                    *presented.borrow_mut() = Some(frame);
                }
            })
            .size_full()
            .into_any_element()
        };
        let drag = self.drag.clone();
        let orbit = self.orbit.clone();
        let preview = self.preview.clone();
        let handle_drag = self.handle_drag.clone();
        let pending = self.pending_transform.clone();
        let pointer = self.pointer.clone();
        let presented = self.presented.clone();
        let drag_navigation = self.navigation.clone();
        let interactive = surface_input(
            div().size_full().child(canvas),
            move |input: SurfaceInput| match input.event {
                SurfaceEvent::PointerDown {
                    button: SurfaceButton::Right,
                    position,
                    ..
                } if !top_down && !drag_navigation.drag_pauses_navigation() => {
                    let cursor = Vec2::new(position.x, position.y);
                    let inspection =
                        Inspection::at_cursor(settings.inspection_zoom, cursor, size.get());
                    set_inspection_zoom(&orbit, Some(inspection));
                }
                SurfaceEvent::PointerUp {
                    button: SurfaceButton::Right,
                    ..
                } => {
                    set_inspection_zoom(&orbit, None);
                }
                SurfaceEvent::PointerDown {
                    position,
                    button: button @ (SurfaceButton::Left | SurfaceButton::Middle),
                    modifiers,
                    ..
                } => {
                    let orbit_drag = button == SurfaceButton::Left && !top_down && modifiers.alt;
                    if button == SurfaceButton::Left && !orbit_drag && pending.active() {
                        return;
                    }
                    let presented = presented.borrow();
                    let shown = (!software)
                        .then(|| visible_request(&presented, &input_view, size.get()))
                        .flatten();
                    if button == SurfaceButton::Left
                        && !orbit_drag
                        && let Some(shown) = shown
                        && shown.orbit.inspection_zoom() == orbit.get().inspection_zoom()
                        && shown.view.same_transform_context(&input_view)
                        && shown.view.preview.is_none()
                        && let Some(gesture) = gizmo::Gesture::begin(
                            &input_view,
                            shown.orbit,
                            size.get(),
                            position,
                            input.scale,
                            shown.view.active_handle,
                        )
                    {
                        orbit.set(shown.orbit);
                        drag_navigation.set_drag_paused(true);
                        *handle_drag.borrow_mut() = Some((input_view.clone(), gesture));
                        drag.set(None);
                    } else {
                        let motion = match button {
                            SurfaceButton::Left if orbit_drag => DragMotion::Orbit,
                            SurfaceButton::Left if !top_down => DragMotion::Look,
                            SurfaceButton::Middle => {
                                let (view, camera) = shown
                                    .map_or((&input_view, orbit.get()), |frame| {
                                        (&frame.view, frame.orbit)
                                    });
                                let point = if top_down {
                                    None
                                } else {
                                    (software || shown.is_some())
                                        .then(|| pick_surface(view, camera, size.get(), position))
                                        .flatten()
                                        .map(|(_, point)| point)
                                        .or_else(|| {
                                            view.selected_transform()
                                                .map(|selected| Vec3::from_array(selected.center))
                                        })
                                };
                                DragMotion::Pan(camera.pan_units_per_pixel(view, size.get(), point))
                            }
                            _ => DragMotion::None,
                        };
                        drag_navigation.set_drag_paused(matches!(motion, DragMotion::Pan(_)));
                        drag.set(Some(Drag {
                            button,
                            motion,
                            start: position,
                            last: position,
                            moved: false,
                        }));
                    }
                }
                SurfaceEvent::PointerMove {
                    position,
                    pressed,
                    modifiers,
                } => {
                    pointer.set(Some(position));
                    if pressed == Some(SurfaceButton::Left)
                        && let Some((_, gesture)) = handle_drag.borrow().as_ref()
                    {
                        preview.set(Some(gesture.transform(position, modifiers.shift)));
                        return;
                    }
                    if let Some(mut gesture) = drag.get()
                        && pressed == Some(gesture.button)
                        && (gesture.button == SurfaceButton::Middle
                            || gesture.moved
                            || gesture.exceeds_click_threshold(position, input.scale))
                    {
                        let previous = orbit.get();
                        let mut camera = previous;
                        let dx = position.x - gesture.last.x;
                        let dy = position.y - gesture.last.y;
                        match gesture.motion {
                            DragMotion::Orbit => {
                                camera.rotate(dx / input.scale, dy / input.scale);
                            }
                            DragMotion::Look => {
                                camera.look(
                                    &input_view,
                                    size.get(),
                                    Vec2::new(dx, dy) * settings.look.multiplier(),
                                );
                            }
                            DragMotion::Pan(units_per_pixel) => {
                                camera.pan_by(top_down, dx, dy, units_per_pixel);
                            }
                            DragMotion::None => {}
                        }
                        if settings.camera_collision
                            && matches!(gesture.motion, DragMotion::Orbit | DragMotion::Pan(_))
                        {
                            camera.constrain_movement(previous, &input_view, size.get());
                        }
                        orbit.set(camera);
                        gesture.last = position;
                        gesture.moved = true;
                        drag.set(Some(gesture));
                    }
                }
                SurfaceEvent::PointerUp {
                    button,
                    position,
                    modifiers,
                    ..
                } => {
                    pointer.set(Some(position));
                    if button == SurfaceButton::Left
                        && let Some((start, gesture)) = handle_drag.borrow_mut().take()
                    {
                        drag_navigation.set_drag_paused(false);
                        preview.set(None);
                        let transform = gesture.transform(position, modifiers.shift);
                        if start.same_transform_context(&input_view)
                            && start.selected_transform() != Some(transform)
                        {
                            let commit = pending.stage(start.clone(), transform);
                            select(ViewportEvent::Transform(Box::new(start), commit));
                        }
                        return;
                    }
                    if let Some(gesture) = drag.get()
                        && gesture.button == button
                    {
                        drag.set(None);
                        drag_navigation.set_drag_paused(false);
                        if button == SurfaceButton::Left
                            && !matches!(gesture.motion, DragMotion::Orbit)
                            && !gesture.moved
                            && !gesture.exceeds_click_threshold(position, input.scale)
                        {
                            let presented = presented.borrow();
                            let camera = if software {
                                #[cfg(target_os = "linux")]
                                let shown = godot.as_ref().map_or_else(
                                    || Some(orbit.get()),
                                    |godot| godot.displayed_camera(&input_view),
                                );
                                #[cfg(not(target_os = "linux"))]
                                let shown = Some(orbit.get());
                                shown.map(|camera| (&input_view, camera))
                            } else {
                                visible_request(&presented, &input_view, size.get())
                                    .map(|frame| (&frame.view, frame.orbit))
                            };
                            if let Some((view, camera)) = camera {
                                select(ViewportEvent::Select {
                                    id: pick_object(view, camera, size.get(), position)
                                        .map(str::to_owned),
                                    extend: modifiers.shift,
                                });
                            }
                        }
                    }
                }
                SurfaceEvent::PointerLeave { .. } => pointer.set(None),
                SurfaceEvent::Scroll { delta, .. } if top_down => {
                    if drag_navigation.drag_pauses_navigation() {
                        return;
                    }
                    let amount = match delta {
                        SurfaceScroll::Lines { y, .. } => y,
                        SurfaceScroll::Pixels { y, .. } => y / 40.,
                    };
                    let mut camera = orbit.get();
                    camera.zoom_map_by(amount);
                    orbit.set(camera);
                }
                _ => {}
            },
        );
        let failure = self
            .error
            .borrow()
            .clone()
            .or_else(|| self.worker.borrow().as_ref().and_then(Worker::error));
        if !software && let Some(message) = failure {
            return div()
                .size_full()
                .p(SPACE_4)
                .text_color(ERROR)
                .child(message)
                .into_any_element();
        }
        self.navigation
            .bind(
                div().size_full().bg(VIEWPORT_SURFACE).child(interactive),
                &self.orbit,
                focus,
                top_down,
            )
            .into_any_element()
    }
}

fn set_inspection_zoom(orbit: &Cell<Orbit>, zoom: Option<Inspection>) -> bool {
    let mut camera = orbit.get();
    let changed = camera.inspection_zoom() != zoom;
    camera.set_inspection_zoom(zoom);
    orbit.set(camera);
    changed
}

fn physical_size(size: gpui::Size<gpui::Pixels>, scale: f32) -> [u32; 2] {
    [size.width, size.height].map(|dimension| (dimension.0 * scale).round().max(1.) as u32)
}

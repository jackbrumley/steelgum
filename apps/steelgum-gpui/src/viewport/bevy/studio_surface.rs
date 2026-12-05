//! The Asset Studio's live view on the GPUI canvas: drag to orbit,
//! middle-drag or Shift-drag to pan, scroll to zoom. The camera lives here,
//! and the editor sets or frames it through [`StudioSurface`]'s methods.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gpui::{AnyElement, Context, Corners, div, gpu_canvas, prelude::*};
use gpui_interop::{
    SurfaceButton, SurfaceEvent, SurfaceInput, SurfacePoint, SurfaceScroll, surface_input,
};
use steelgum_platform::error_chain::ErrorChain;

use super::studio::{StudioFrame, StudioRequest, StudioWorker};
use super::surface::{Notifications, physical_size};
use crate::studio::live::orbit::OrbitCamera;
use crate::ui::tokens::{ERROR, SPACE_4, VIEWPORT_SURFACE};
use crate::viewport::StudioView;

/// Pixels a scroll of one line stands for, when the platform reports pixels.
const PIXELS_PER_LINE: f32 = 40.;

/// The camera gesture a held button drives.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Gesture {
    Orbit {
        button: SurfaceButton,
        last: SurfacePoint,
    },
    Pan {
        button: SurfaceButton,
        last: SurfacePoint,
    },
}

#[derive(Default)]
pub(in crate::viewport) struct StudioSurface {
    worker: Rc<RefCell<Option<StudioWorker>>>,
    presented: Rc<RefCell<Option<Arc<StudioFrame>>>>,
    notifications: Notifications,
    camera: Rc<Cell<Option<OrbitCamera>>>,
    gesture: Rc<Cell<Option<Gesture>>>,
    /// The canvas size in physical pixels, from the last paint.
    size: Rc<Cell<[u32; 2]>>,
    error: Rc<RefCell<Option<String>>>,
}

impl StudioSurface {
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

    pub fn camera(&self) -> Option<OrbitCamera> {
        self.camera.get()
    }

    pub fn set_camera(&self, camera: OrbitCamera) {
        self.camera.set(Some(camera));
        self.gesture.set(None);
    }

    /// Width over height of the canvas, or square before its first paint.
    pub fn aspect(&self) -> f32 {
        let [width, height] = self.size.get();
        if width == 0 || height == 0 {
            1.
        } else {
            width as f32 / height as f32
        }
    }

    /// Whether the drawn frame shows `view` from the current camera.
    pub fn settled(&self, view: &StudioView) -> bool {
        let presented = self.presented.borrow();
        presented.as_ref().is_some_and(|frame| {
            Some(frame.request.camera) == self.camera.get() && frame.request.view.same_pose(view)
        })
    }

    pub fn rendered_frames(&self) -> u64 {
        self.worker
            .borrow()
            .as_ref()
            .map_or(0, StudioWorker::frames)
    }

    pub fn element(&self, view: StudioView) -> AnyElement {
        let failure = self
            .error
            .borrow()
            .clone()
            .or_else(|| self.worker.borrow().as_ref().and_then(StudioWorker::error));
        if let Some(message) = failure {
            return div()
                .size_full()
                .p(SPACE_4)
                .text_color(ERROR)
                .child(message)
                .into_any_element();
        }
        let worker = Rc::clone(&self.worker);
        let error = Rc::clone(&self.error);
        let camera = Rc::clone(&self.camera);
        let ready = self.notifications.ready.clone();
        let presented = Rc::clone(&self.presented);
        let size = Rc::clone(&self.size);
        let canvas = gpu_canvas(move |gpu| {
            let Some(camera) = camera.get() else {
                return;
            };
            let viewport_size = physical_size(gpu.bounds().size, gpu.scale_factor());
            size.set(viewport_size);
            let mut worker = worker.borrow_mut();
            let worker = match &mut *worker {
                Some(worker) => worker,
                slot @ None => match StudioWorker::start(gpu, ready.clone()) {
                    Ok(worker) => slot.insert(worker),
                    Err(failure) => {
                        let message = format!(
                            "The Asset Studio view could not start: {}",
                            ErrorChain(failure.as_ref())
                        );
                        steelgum_platform::log::error(&message);
                        *error.borrow_mut() = Some(message);
                        let _ = ready.try_send(());
                        return;
                    }
                },
            };
            worker.request(StudioRequest {
                view: view.clone(),
                camera,
                viewport_size,
            });
            if let Some(frame) = worker.latest() {
                gpu.paint_texture(frame.image.handle.clone(), Corners::default(), 1.0, false);
                *presented.borrow_mut() = Some(frame);
            }
        })
        .size_full()
        .into_any_element();
        let camera = Rc::clone(&self.camera);
        let gesture = Rc::clone(&self.gesture);
        let size = Rc::clone(&self.size);
        let interactive = surface_input(
            div().size_full().child(canvas),
            move |input: SurfaceInput| {
                let Some(mut current) = camera.get() else {
                    return;
                };
                match input.event {
                    SurfaceEvent::PointerDown {
                        position,
                        button,
                        modifiers,
                        ..
                    } => gesture.set(match button {
                        SurfaceButton::Left if modifiers.shift => Some(Gesture::Pan {
                            button,
                            last: position,
                        }),
                        SurfaceButton::Left => Some(Gesture::Orbit {
                            button,
                            last: position,
                        }),
                        SurfaceButton::Middle => Some(Gesture::Pan {
                            button,
                            last: position,
                        }),
                        SurfaceButton::Right | SurfaceButton::Other => None,
                    }),
                    SurfaceEvent::PointerMove {
                        position,
                        pressed: Some(pressed),
                        ..
                    } => {
                        let height = size.get()[1] as f32;
                        let next = match gesture.get() {
                            Some(Gesture::Orbit { button, last }) if button == pressed => {
                                current.orbit(
                                    (position.x - last.x) / input.scale,
                                    (position.y - last.y) / input.scale,
                                );
                                Some(Gesture::Orbit {
                                    button,
                                    last: position,
                                })
                            }
                            Some(Gesture::Pan { button, last }) if button == pressed => {
                                current.pan(position.x - last.x, position.y - last.y, height);
                                Some(Gesture::Pan {
                                    button,
                                    last: position,
                                })
                            }
                            other => other,
                        };
                        gesture.set(next);
                        camera.set(Some(current));
                    }
                    SurfaceEvent::PointerUp { button, .. } => {
                        let held = match gesture.get() {
                            Some(Gesture::Orbit { button, .. } | Gesture::Pan { button, .. }) => {
                                Some(button)
                            }
                            None => None,
                        };
                        if held == Some(button) {
                            gesture.set(None);
                        }
                    }
                    SurfaceEvent::Scroll { delta, .. } => {
                        let lines = match delta {
                            SurfaceScroll::Lines { y, .. } => y,
                            SurfaceScroll::Pixels { y, .. } => y / PIXELS_PER_LINE,
                        };
                        current.zoom(lines);
                        camera.set(Some(current));
                    }
                    SurfaceEvent::PointerMove { pressed: None, .. }
                    | SurfaceEvent::PointerEnter { .. }
                    | SurfaceEvent::PointerLeave { .. } => {}
                }
            },
        );
        div()
            .size_full()
            .bg(VIEWPORT_SURFACE)
            .child(interactive)
            .into_any_element()
    }
}

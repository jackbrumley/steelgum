use std::cell::Cell;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use glam::Vec3;
use gpui::{Div, FocusHandle, IntoElement, Modifiers, Window, prelude::*};

use super::View;
use super::camera::Orbit;
use crate::settings::MovementSpeed;
use steelgum_platform::error_chain::ErrorChain;

#[cfg(target_os = "linux")]
mod x11;

#[derive(Clone, Copy)]
pub(super) enum MovementKey {
    Left,
    Right,
    Up,
    Backward,
    Forward,
}

impl MovementKey {
    pub fn read(key: &str) -> Option<Self> {
        Some(match key.as_bytes() {
            b"a" | b"A" => Self::Left,
            b"d" | b"D" => Self::Right,
            b"space" => Self::Up,
            b"s" | b"S" => Self::Backward,
            b"w" | b"W" => Self::Forward,
            _ => return None,
        })
    }
}

#[derive(Clone, Default)]
pub(in crate::viewport) struct NavigationInput {
    movement: Rc<Cell<Movement>>,
    drag_paused: Rc<Cell<bool>>,
    collision: Rc<RefCell<Option<CollisionView>>>,
    #[cfg(target_os = "linux")]
    x11_keyboard: Rc<std::cell::RefCell<Option<x11::Keyboard>>>,
}

struct CollisionView {
    view: View,
    size: Rc<Cell<[u32; 2]>>,
}

#[derive(Clone, Copy, Default)]
struct Movement {
    top_down: bool,
    speed: MovementSpeed,
    held: [bool; 5],
    last_frame: Option<Instant>,
    frame_scheduled: bool,
}

impl Movement {
    fn direction(self, modifiers: Modifiers) -> Vec3 {
        let [left, right, up, backward, forward] = self.held.map(f32::from);
        let down = f32::from(!self.top_down && modifiers.control);
        Vec3::new(right - left, up - down, forward - backward)
    }

    fn has_input(self, modifiers: Modifiers) -> bool {
        self.held.into_iter().any(|held| held) || (!self.top_down && modifiers.control)
    }
}

impl NavigationInput {
    pub fn bind(
        &self,
        container: Div,
        orbit: &Rc<Cell<Orbit>>,
        focus: &FocusHandle,
        top_down: bool,
    ) -> impl IntoElement + use<> {
        let focus_on_click = focus.clone();
        let click_input = self.clone();
        let click_orbit = Rc::clone(orbit);
        let modifier_focus = focus.clone();
        let modifier_input = self.clone();
        let modifier_orbit = Rc::clone(orbit);
        let key_focus = focus.clone();
        let key_input = self.clone();
        let key_orbit = Rc::clone(orbit);
        let releases = self.clone();
        container
            .id("viewport-navigation")
            .track_focus(focus)
            .capture_any_mouse_down(move |event, window, cx| {
                focus_on_click.focus(window, cx);
                if !top_down && event.modifiers.control {
                    click_input.wake(&click_orbit, &focus_on_click, window);
                }
            })
            .on_modifiers_changed(move |event, window, _| {
                if !top_down && event.modifiers.control && modifier_focus.is_focused(window) {
                    modifier_input.wake(&modifier_orbit, &modifier_focus, window);
                }
            })
            .on_key_down(move |event, window, cx| {
                let key = &event.keystroke;
                if !key.modifiers.alt
                    && !key.modifiers.platform
                    && (!top_down || !key.modifiers.control)
                    && let Some(key) = MovementKey::read(&key.key)
                    && !(top_down && matches!(key, MovementKey::Up))
                {
                    if !event.is_held {
                        key_input.start(key, &key_orbit, &key_focus, window);
                    }
                    cx.stop_propagation();
                }
            })
            .capture_key_up(move |event, _, _| {
                if let Some(key) = MovementKey::read(&event.keystroke.key) {
                    releases.release(key);
                }
            })
    }

    #[cfg(target_os = "linux")]
    pub fn observe_window(&self, window: &Window, cx: &gpui::App) {
        match x11::Keyboard::connect(window, cx) {
            Ok(keyboard) => *self.x11_keyboard.borrow_mut() = keyboard,
            Err(error) => steelgum_platform::log::warn(format_args!(
                "Could not check X11 viewport key state: {}",
                ErrorChain(error.as_ref())
            )),
        }
    }

    pub fn stop(&self) {
        self.cancel();
        self.set_drag_paused(false);
    }

    pub fn cancel(&self) {
        let mut input = self.movement.get();
        input.held.fill(false);
        input.last_frame = None;
        self.movement.set(input);
    }

    pub fn set_drag_paused(&self, paused: bool) {
        self.drag_paused.set(paused);
    }

    pub fn drag_pauses_navigation(&self) -> bool {
        self.drag_paused.get()
    }

    pub(in crate::viewport) fn move_camera(
        &self,
        camera: &mut Orbit,
        top_down: bool,
        direction: Vec3,
        seconds: f32,
        fast: bool,
    ) {
        if direction != Vec3::ZERO && !self.drag_pauses_navigation() {
            let previous = *camera;
            camera.navigate(
                top_down,
                direction,
                seconds,
                self.movement.get().speed.units_per_second(fast),
            );
            if let Some(collision) = self.collision.borrow().as_ref() {
                camera.constrain_movement(previous, &collision.view, collision.size.get());
            }
        }
    }

    pub fn configure_collision(&self, view: &View, size: &Rc<Cell<[u32; 2]>>, enabled: bool) {
        *self.collision.borrow_mut() = (enabled && !view.top_down).then(|| CollisionView {
            view: view.clone(),
            size: Rc::clone(size),
        });
    }

    pub fn configure(&self, top_down: bool, speed: MovementSpeed) {
        let mut input = self.movement.get();
        if input.top_down != top_down {
            input.held.fill(false);
            input.top_down = top_down;
            self.set_drag_paused(false);
        }
        input.speed = speed;
        self.movement.set(input);
    }

    pub fn start(
        &self,
        key: MovementKey,
        orbit: &Rc<Cell<Orbit>>,
        focus: &FocusHandle,
        window: &Window,
    ) {
        let mut input = self.movement.get();
        input.held[key as usize] = true;
        self.movement.set(input);
        self.wake(orbit, focus, window);
    }

    pub fn wake(&self, orbit: &Rc<Cell<Orbit>>, focus: &FocusHandle, window: &Window) {
        let mut input = self.movement.get();
        #[cfg(target_os = "linux")]
        if input.last_frame.is_none() {
            self.x11_check(|keyboard| keyboard.refresh_mapping());
        }
        input.last_frame.get_or_insert_with(Instant::now);
        self.movement.set(input);
        if !input.frame_scheduled {
            self.clone()
                .schedule(Rc::clone(orbit), focus.clone(), window);
        }
    }

    pub fn release(&self, key: MovementKey) {
        let mut input = self.movement.get();
        input.held[key as usize] = false;
        self.movement.set(input);
    }

    #[cfg(target_os = "linux")]
    fn x11_check(&self, check: impl FnOnce(&mut x11::Keyboard) -> anyhow::Result<()>) {
        let mut keyboard = self.x11_keyboard.borrow_mut();
        if let Some(checker) = keyboard.as_mut()
            && let Err(error) = check(checker)
        {
            steelgum_platform::log::warn(format_args!(
                "Could not check X11 viewport key state: {}",
                ErrorChain(error.as_ref())
            ));
            *keyboard = None;
        }
    }

    fn schedule(self, orbit: Rc<Cell<Orbit>>, focus: FocusHandle, window: &Window) {
        let mut input = self.movement.get();
        input.frame_scheduled = true;
        self.movement.set(input);
        window.on_next_frame(move |window, _| {
            let mut input = self.movement.get();
            input.frame_scheduled = false;
            let mut camera = orbit.get();
            // Ctrl and Shift are live modifier state. A consumed modifier event
            // must not leave descent or boost latched in the movement loop.
            let modifiers = window.modifiers();
            let focused = window.is_window_active() && focus.is_focused(window);
            #[cfg(target_os = "linux")]
            if focused && input.held.into_iter().any(|held| held) {
                self.x11_check(|keyboard| keyboard.clear_released(&mut input.held));
            }
            if let Some(previous) = input.last_frame
                && focused
                && input.has_input(modifiers)
            {
                let now = Instant::now();
                self.move_camera(
                    &mut camera,
                    input.top_down,
                    input.direction(modifiers),
                    now.duration_since(previous).as_secs_f32().min(0.05),
                    modifiers.shift,
                );
                if camera != orbit.get() {
                    orbit.set(camera);
                    window.refresh();
                }
                input.last_frame = Some(now);
                self.movement.set(input);
                self.schedule(orbit, focus, window);
            } else {
                input.held.fill(false);
                input.last_frame = None;
                self.movement.set(input);
            }
        });
    }
}

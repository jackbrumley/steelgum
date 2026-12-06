//! Authored input actions for Bevy runners.
//!
//! [`InputActionsPlugin`] resolves the project's actions from Bevy's keyboard,
//! mouse button and mouse wheel state in `PreUpdate`. Game systems read
//! [`InputActions`] by action handle instead of checking a `KeyCode`.

use bevy::{
    input::{
        InputSystems,
        mouse::{AccumulatedMouseScroll, MouseButton, MouseScrollUnit},
    },
    prelude::*,
};
use steelgum::input::{
    ActionId, ActionState, Binding, ContextId, Input, InputMap, InputSource, Key, Modifiers,
    MouseButton as AuthoredButton, StrengthOutOfRange, Wheel,
};

/// Adds [`InputActions`] and updates it every frame after Bevy reads input.
pub struct InputActionsPlugin {
    actions: InputActions,
}

impl InputActionsPlugin {
    pub fn new(map: InputMap, context: ContextId) -> Self {
        Self {
            actions: InputActions::new(map, context),
        }
    }
}

/// The `PreUpdate` set that resolves actions. Order a system that chooses
/// the live context before it, and systems that read actions after it.
#[derive(Clone, Debug, Hash, PartialEq, Eq, SystemSet)]
pub struct InputActionsSystems;

impl Plugin for InputActionsPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.actions.clone())
            .configure_sets(PreUpdate, InputActionsSystems.after(InputSystems))
            .add_systems(PreUpdate, update_input_actions.in_set(InputActionsSystems));
    }
}

/// The bindings in effect and which actions are pressed this frame.
#[derive(Clone, Resource)]
pub struct InputActions {
    map: InputMap,
    state: ActionState,
    wheel: WheelTravel,
}

impl InputActions {
    pub fn new(map: InputMap, context: ContextId) -> Self {
        let state = ActionState::new(&map, context);
        Self {
            map,
            state,
            wheel: WheelTravel::default(),
        }
    }

    pub fn map(&self) -> &InputMap {
        &self.map
    }

    /// The map to rebind. Changes apply from the next frame.
    pub fn map_mut(&mut self) -> &mut InputMap {
        &mut self.map
    }

    pub fn context(&self) -> ContextId {
        self.state.context()
    }

    /// Choose the live context. Actions outside it release on the next frame.
    pub fn set_context(&mut self, context: ContextId) {
        self.state.set_context(context);
    }

    pub fn pressed(&self, action: ActionId) -> bool {
        self.state.pressed(action)
    }

    pub fn just_pressed(&self, action: ActionId) -> bool {
        self.state.just_pressed(action)
    }

    pub fn just_released(&self, action: ActionId) -> bool {
        self.state.just_released(action)
    }

    /// The action's value from 0 to 1: a held binding gives 1, an analog hold its strength.
    pub fn value(&self, action: ActionId) -> f32 {
        self.state.value(action)
    }

    /// -1 to 1 from a pair of opposing actions, analog holds included.
    pub fn axis(&self, negative: ActionId, positive: ActionId) -> f32 {
        self.state.axis(negative, positive)
    }

    /// The view turn asked for this frame, `[yaw left, pitch up]` in degrees.
    /// Scripted routes turn the view through it; add it to the view as a
    /// player's look.
    pub fn look_degrees(&self) -> [f32; 2] {
        self.state.look_degrees()
    }

    /// Hold an action at an analog strength from 0 to 1 from the next frame.
    pub fn hold(&mut self, action: ActionId, strength: f32) -> Result<(), StrengthOutOfRange> {
        self.state.hold(action, strength)
    }

    /// End every analog hold from the next frame.
    pub fn end_holds(&mut self) {
        self.state.end_holds();
    }

    /// Switch off every toggled action from the next frame, for example when
    /// the player's character is suspended or dies.
    pub fn end_toggles(&mut self) {
        self.state.end_toggles();
    }

    /// Turn the view by `[yaw left, pitch up]` degrees in the next frame.
    pub fn turn(&mut self, degrees: [f32; 2]) {
        self.state.turn(degrees);
    }

    /// Release every action, for example when the window loses focus.
    pub fn release_all(&mut self) {
        self.state.release_all();
    }
}

fn update_input_actions(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    mut actions: ResMut<InputActions>,
) {
    let actions = &mut *actions;
    let source = BevyInput {
        keys: &keys,
        mouse: &mouse,
        wheel: actions.wheel.step(&scroll),
    };
    actions.state.update(&actions.map, &source);
}

/// Pixels of smooth scrolling, as touchpads report it, that make one step.
const PIXELS_PER_WHEEL_STEP: f32 = 50.;

/// Wheel travel towards the next step, so fractional and pixel scrolling
/// still step once per notch-sized movement.
#[derive(Clone, Copy, Debug, Default)]
struct WheelTravel(f32);

impl WheelTravel {
    /// The step this frame's scroll completes. At most one step fires per
    /// frame and travel beyond it is dropped, so a fast flick cannot queue
    /// steps for later frames. Reversing direction starts a new step.
    fn step(&mut self, scroll: &AccumulatedMouseScroll) -> Option<Wheel> {
        let steps = match scroll.unit {
            MouseScrollUnit::Line => scroll.delta.y,
            MouseScrollUnit::Pixel => scroll.delta.y / PIXELS_PER_WHEEL_STEP,
        };
        if steps == 0. {
            return None;
        }
        if self.0 * steps < 0. {
            self.0 = 0.;
        }
        self.0 += steps;
        if self.0.abs() < 1. {
            return None;
        }
        let wheel = if self.0 > 0. { Wheel::Up } else { Wheel::Down };
        self.0 = self.0.fract();
        Some(wheel)
    }
}

struct BevyInput<'a> {
    keys: &'a ButtonInput<KeyCode>,
    mouse: &'a ButtonInput<MouseButton>,
    wheel: Option<Wheel>,
}

impl InputSource for BevyInput<'_> {
    fn pressed(&self, input: Input) -> bool {
        match input {
            Input::Key(key) => self.keys.pressed(key_code(key)),
            Input::Mouse(button) => self.mouse.pressed(mouse_button(button)),
            // A wheel step is a press and release within one frame.
            Input::Wheel(_) => false,
        }
    }

    fn just_pressed(&self, input: Input) -> bool {
        match input {
            Input::Key(key) => self.keys.just_pressed(key_code(key)),
            Input::Mouse(button) => self.mouse.just_pressed(mouse_button(button)),
            Input::Wheel(wheel) => self.wheel == Some(wheel),
        }
    }
}

/// The binding the player is pressing, for a rebinding screen.
///
/// Returns a key, mouse button or wheel direction used this frame with the
/// modifiers held. A modifier key on its own, such as `ShiftLeft` for sprint,
/// is returned when it is released without another input.
pub fn pressed_binding(
    keys: &ButtonInput<KeyCode>,
    mouse: &ButtonInput<MouseButton>,
    scroll: &AccumulatedMouseScroll,
) -> Option<Binding> {
    let modifier_keys: Vec<_> = Key::all().take(8).map(key_code).collect();
    let pressed = keys
        .get_just_pressed()
        .filter(|code| !modifier_keys.contains(code))
        .find_map(|code| key_from_code(*code).map(Input::Key))
        .or_else(|| {
            mouse
                .get_just_pressed()
                .find_map(|button| authored_button(*button).map(Input::Mouse))
        })
        .or_else(|| {
            let y = scroll.delta.y;
            (y != 0.).then_some(Input::Wheel(if y > 0. { Wheel::Up } else { Wheel::Down }))
        });
    if let Some(input) = pressed {
        let modifiers = [
            (
                Modifiers::CTRL,
                [KeyCode::ControlLeft, KeyCode::ControlRight],
            ),
            (Modifiers::ALT, [KeyCode::AltLeft, KeyCode::AltRight]),
            (Modifiers::SHIFT, [KeyCode::ShiftLeft, KeyCode::ShiftRight]),
            (Modifiers::SUPER, [KeyCode::SuperLeft, KeyCode::SuperRight]),
        ]
        .into_iter()
        .filter(|(_, codes)| keys.any_pressed(*codes))
        .fold(Modifiers::NONE, |held, (modifier, _)| held.with(modifier));
        return Some(Binding { modifiers, input });
    }
    let others_held = keys.get_pressed().any(|code| !modifier_keys.contains(code))
        || mouse.get_pressed().next().is_some();
    if others_held {
        return None;
    }
    keys.get_just_released()
        .find(|code| modifier_keys.contains(code))
        .and_then(|code| key_from_code(*code))
        .map(|key| Binding::new(Input::Key(key)))
}

pub fn key_code(key: Key) -> KeyCode {
    KEY_CODES[key.index()]
}

pub fn key_from_code(code: KeyCode) -> Option<Key> {
    KEY_CODES
        .iter()
        .position(|known| *known == code)
        .and_then(|index| Key::all().nth(index))
}

pub fn mouse_button(button: AuthoredButton) -> MouseButton {
    match button {
        AuthoredButton::Left => MouseButton::Left,
        AuthoredButton::Right => MouseButton::Right,
        AuthoredButton::Middle => MouseButton::Middle,
        AuthoredButton::Back => MouseButton::Back,
        AuthoredButton::Forward => MouseButton::Forward,
    }
}

fn authored_button(button: MouseButton) -> Option<AuthoredButton> {
    Some(match button {
        MouseButton::Left => AuthoredButton::Left,
        MouseButton::Right => AuthoredButton::Right,
        MouseButton::Middle => AuthoredButton::Middle,
        MouseButton::Back => AuthoredButton::Back,
        MouseButton::Forward => AuthoredButton::Forward,
        MouseButton::Other(_) => return None,
    })
}

/// Bevy key codes in `steelgum::input::KEY_NAMES` order. A test checks that
/// each entry's name matches.
const KEY_CODES: [KeyCode; 104] = {
    use bevy::input::keyboard::KeyCode::*;
    [
        ShiftLeft,
        ShiftRight,
        ControlLeft,
        ControlRight,
        AltLeft,
        AltRight,
        SuperLeft,
        SuperRight,
        KeyA,
        KeyB,
        KeyC,
        KeyD,
        KeyE,
        KeyF,
        KeyG,
        KeyH,
        KeyI,
        KeyJ,
        KeyK,
        KeyL,
        KeyM,
        KeyN,
        KeyO,
        KeyP,
        KeyQ,
        KeyR,
        KeyS,
        KeyT,
        KeyU,
        KeyV,
        KeyW,
        KeyX,
        KeyY,
        KeyZ,
        Digit0,
        Digit1,
        Digit2,
        Digit3,
        Digit4,
        Digit5,
        Digit6,
        Digit7,
        Digit8,
        Digit9,
        Backquote,
        Backslash,
        BracketLeft,
        BracketRight,
        Comma,
        Equal,
        IntlBackslash,
        Minus,
        Period,
        Quote,
        Semicolon,
        Slash,
        Backspace,
        CapsLock,
        Enter,
        Space,
        Tab,
        Escape,
        Delete,
        End,
        Home,
        Insert,
        PageDown,
        PageUp,
        ArrowDown,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        NumLock,
        Numpad0,
        Numpad1,
        Numpad2,
        Numpad3,
        Numpad4,
        Numpad5,
        Numpad6,
        Numpad7,
        Numpad8,
        Numpad9,
        NumpadAdd,
        NumpadDecimal,
        NumpadDivide,
        NumpadEnter,
        NumpadMultiply,
        NumpadSubtract,
        F1,
        F2,
        F3,
        F4,
        F5,
        F6,
        F7,
        F8,
        F9,
        F10,
        F11,
        F12,
        PrintScreen,
        ScrollLock,
        Pause,
    ]
};

#[cfg(test)]
mod tests {
    use super::*;
    use steelgum::input::{InputConfig, KEY_NAMES};

    #[test]
    fn key_codes_match_the_authored_key_names() {
        assert_eq!(KEY_CODES.len(), KEY_NAMES.len());
        for (code, name) in KEY_CODES.iter().zip(KEY_NAMES) {
            assert_eq!(format!("{code:?}"), *name);
        }
        for key in Key::all() {
            assert_eq!(key_from_code(key_code(key)), Some(key));
        }
    }

    #[test]
    fn plugin_resolves_actions_from_bevy_input() {
        let config: InputConfig = serde_json::from_str(
            r#"{"contexts":[{"id":"play","uuid":"01900000-0000-7000-8000-0000000000c1","label":"Play"}],
                "actions":[{"id":"jump","uuid":"01900000-0000-7000-8000-000000000102","label":"Jump","context":"01900000-0000-7000-8000-0000000000c1","bindings":["Space","MouseRight"],"mode":"hold"}]}"#,
        )
        .expect("valid input");
        let map = InputMap::new(config).expect("valid map");
        let jump = map.action_by_label("jump").expect("jump");
        let context = map.context("play").expect("play");
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseScroll>()
            .add_plugins(InputActionsPlugin::new(map, context));

        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Right);
        app.update();
        let actions = app.world().resource::<InputActions>();
        assert!(actions.pressed(jump) && actions.just_pressed(jump));

        let mut mouse = app.world_mut().resource_mut::<ButtonInput<MouseButton>>();
        mouse.clear();
        mouse.release(MouseButton::Right);
        app.update();
        assert!(app.world().resource::<InputActions>().just_released(jump));
    }

    #[test]
    fn plugin_fires_one_step_per_wheel_notch() {
        let config: InputConfig = serde_json::from_str(
            r#"{"contexts":[{"id":"play","uuid":"01900000-0000-7000-8000-0000000000c1","label":"Play"}],
                "actions":[{"id":"next","uuid":"01900000-0000-7000-8000-000000000104","label":"Next","context":"01900000-0000-7000-8000-0000000000c1","bindings":["WheelDown"],"mode":"hold"},
                           {"id":"previous","uuid":"01900000-0000-7000-8000-000000000105","label":"Previous","context":"01900000-0000-7000-8000-0000000000c1","bindings":["WheelUp"],"mode":"hold"}]}"#,
        )
        .expect("valid input");
        let map = InputMap::new(config).expect("valid map");
        let next = map.action_by_label("next").expect("next");
        let previous = map.action_by_label("previous").expect("previous");
        let context = map.context("play").expect("play");
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseScroll>()
            .add_plugins(InputActionsPlugin::new(map, context));
        let scroll = |app: &mut App, unit, y| {
            *app.world_mut().resource_mut::<AccumulatedMouseScroll>() = AccumulatedMouseScroll {
                unit,
                delta: Vec2::new(0., y),
            };
            app.update();
            let actions = app.world().resource::<InputActions>();
            (actions.just_pressed(next), actions.just_pressed(previous))
        };

        // Notches on consecutive frames each step; a still frame does not.
        assert_eq!(scroll(&mut app, MouseScrollUnit::Line, -1.), (true, false));
        assert_eq!(scroll(&mut app, MouseScrollUnit::Line, -3.), (true, false));
        assert_eq!(scroll(&mut app, MouseScrollUnit::Line, 0.), (false, false));
        assert_eq!(scroll(&mut app, MouseScrollUnit::Line, 1.), (false, true));
        // Smooth scrolling steps once it has travelled a notch.
        assert_eq!(
            scroll(&mut app, MouseScrollUnit::Pixel, -30.),
            (false, false)
        );
        assert_eq!(
            scroll(&mut app, MouseScrollUnit::Pixel, -30.),
            (true, false)
        );
        // Reversing starts a fresh step instead of cancelling travel.
        assert_eq!(
            scroll(&mut app, MouseScrollUnit::Pixel, -30.),
            (false, false)
        );
        assert_eq!(
            scroll(&mut app, MouseScrollUnit::Pixel, 30.),
            (false, false)
        );
        assert_eq!(scroll(&mut app, MouseScrollUnit::Pixel, 30.), (false, true));
    }

    #[test]
    fn captures_a_chord_for_rebinding() {
        let mut keys = ButtonInput::<KeyCode>::default();
        let mouse = ButtonInput::<MouseButton>::default();
        let still = AccumulatedMouseScroll::default();
        keys.press(KeyCode::ShiftLeft);
        assert_eq!(pressed_binding(&keys, &mouse, &still), None);
        keys.clear();
        keys.press(KeyCode::Tab);
        assert_eq!(
            pressed_binding(&keys, &mouse, &still).map(|binding| binding.to_string()),
            Some("Shift+Tab".into())
        );
        keys.clear();
        let down = AccumulatedMouseScroll {
            unit: MouseScrollUnit::Line,
            delta: Vec2::new(0., -1.),
        };
        assert_eq!(
            pressed_binding(&keys, &mouse, &down).map(|binding| binding.to_string()),
            Some("Shift+WheelDown".into())
        );
        let mut keys = ButtonInput::<KeyCode>::default();
        keys.press(KeyCode::ShiftLeft);
        keys.clear();
        keys.release(KeyCode::ShiftLeft);
        assert_eq!(
            pressed_binding(&keys, &mouse, &still).map(|binding| binding.to_string()),
            Some("ShiftLeft".into())
        );
    }
}

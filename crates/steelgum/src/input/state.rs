//! Per-frame action state resolved from physical input, analog holds and
//! look turns.
//!
//! Every action has a value from 0 to 1. A held binding gives 1. An analog
//! hold, such as a scripted route's or a future gamepad stick's, gives its
//! own strength. An axis is a pair of opposing actions, so a movement of
//! `[x, y]` is the values of four actions. A look turn is the view rotation
//! asked for this frame in degrees, so the game applies scripted turns the
//! way it applies a player's.
//!
//! An action in [`BindingMode::Toggle`] latches: a press, from a binding or
//! a starting analog hold, switches it on at full value and the next press
//! switches it off. It reads exactly as a held action meanwhile.

use thiserror::Error;

use super::{ActionId, Binding, BindingMode, ContextId, Input, InputMap};

/// An analog hold outside 0 to 1, or not a number.
#[derive(Clone, Copy, Debug, Error, PartialEq)]
#[error("an analog strength must be a number from 0 to 1, not {0}")]
pub struct StrengthOutOfRange(pub f32);

/// Whether `strength` is a valid analog hold: finite and from 0 to 1.
pub fn valid_strength(strength: f32) -> bool {
    strength.is_finite() && (0. ..=1.).contains(&strength)
}

/// Where a toggled action stands. A held action is always `Off`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Toggle {
    Off,
    On,
}

impl Toggle {
    /// The state after this frame: a press switches it, and an action that
    /// is not live, or not toggled, is off.
    fn next(self, mode: BindingMode, live: bool, tapped: bool) -> Self {
        match (mode, live, tapped, self) {
            (BindingMode::Hold, ..) | (BindingMode::Toggle, false, ..) => Self::Off,
            (BindingMode::Toggle, true, false, state) => state,
            (BindingMode::Toggle, true, true, Self::Off) => Self::On,
            (BindingMode::Toggle, true, true, Self::On) => Self::Off,
        }
    }
}

/// The physical input state a runner reports each frame.
pub trait InputSource {
    /// Whether the input is held now.
    fn pressed(&self, input: Input) -> bool;
    /// Whether the input went down since the previous frame. A press and
    /// release within one frame still counts.
    fn just_pressed(&self, input: Input) -> bool;
}

/// Which actions are pressed in the live context, updated once per frame.
#[derive(Clone, Debug)]
pub struct ActionState {
    context: ContextId,
    pressed: Vec<bool>,
    just_pressed: Vec<bool>,
    just_released: Vec<bool>,
    /// Each action's value this frame, from 0 to 1.
    values: Vec<f32>,
    /// Analog holds by action, kept until changed. Zero is no hold.
    holds: Vec<f32>,
    /// Holds that started since the last update, which count as a press.
    holds_started: Vec<bool>,
    /// Each toggled action's state, switched by presses.
    toggles: Vec<Toggle>,
    /// Look turns asked for since the last update, `[yaw left, pitch up]` in degrees.
    pending_look: [f32; 2],
    /// This frame's look turn.
    look: [f32; 2],
}

impl ActionState {
    pub fn new(map: &InputMap, context: ContextId) -> Self {
        let count = map.bindings.len();
        Self {
            context,
            pressed: vec![false; count],
            just_pressed: vec![false; count],
            just_released: vec![false; count],
            values: vec![0.; count],
            holds: vec![0.; count],
            holds_started: vec![false; count],
            toggles: vec![Toggle::Off; count],
            pending_look: [0.; 2],
            look: [0.; 2],
        }
    }

    pub fn context(&self) -> ContextId {
        self.context
    }

    /// Choose the live context. Actions outside it release on the next update.
    pub fn set_context(&mut self, context: ContextId) {
        self.context = context;
    }

    /// Resolve every action from the current physical input.
    ///
    /// A binding with modifiers takes precedence over a binding of the same
    /// input with fewer modifiers, so `Shift+Tab` does not also trigger `Tab`.
    ///
    /// An action is only `just_pressed` when one of its inputs went down this
    /// frame. An input already held when its action becomes live, after a
    /// context change or a released modifier, presses the action without
    /// triggering it, so the Escape that opens a menu does not also close it.
    ///
    /// An analog hold presses its action at its strength while the action
    /// is live; a held binding still gives the full value. The look turns
    /// asked for since the last update become this frame's look.
    ///
    /// A toggled action is pressed at full value from the press that
    /// switches it on until the press that switches it off, or until it
    /// stops being live.
    pub fn update(&mut self, map: &InputMap, source: &impl InputSource) {
        let live = |action: ActionId| map.is_live(action, self.context);
        let held = |binding: &Binding| {
            binding
                .modifiers
                .keys()
                .all(|keys| keys.iter().any(|key| source.pressed(Input::Key(*key))))
        };
        let chords: Vec<Binding> = map
            .actions()
            .filter(|(action, _)| live(*action))
            .flat_map(|(action, _)| map.bindings(action))
            .filter(|binding| !binding.modifiers.is_empty() && held(binding))
            .copied()
            .collect();
        let effective = |binding: &Binding| {
            held(binding)
                && !chords.iter().any(|chord| {
                    chord.input == binding.input
                        && chord.modifiers != binding.modifiers
                        && chord.modifiers.contains(binding.modifiers)
                })
        };
        for (action, _) in map.actions() {
            let index = action.0;
            let was_pressed = self.pressed[index];
            let (held, tapped, hold) = if live(action) {
                let (held, tapped) = map
                    .bindings(action)
                    .iter()
                    .filter(|binding| effective(binding))
                    .fold((false, false), |(held, tapped), binding| {
                        (
                            held || source.pressed(binding.input),
                            tapped || source.just_pressed(binding.input),
                        )
                    });
                (held, tapped || self.holds_started[index], self.holds[index])
            } else {
                (false, false, 0.)
            };
            let mode = map.binding_mode(action);
            let toggle = self.toggles[index].next(mode, live(action), tapped);
            self.toggles[index] = toggle;
            let (pressed, value) = match (mode, toggle) {
                (BindingMode::Toggle, Toggle::On) => (true, 1.),
                (BindingMode::Toggle, Toggle::Off) => (false, 0.),
                (BindingMode::Hold, _) => (held || hold > 0., if held { 1. } else { hold }),
            };
            self.pressed[index] = pressed;
            // A held action's press and release within one frame still
            // counts; a toggle only switches on from a press.
            self.just_pressed[index] =
                !was_pressed && (pressed || mode == BindingMode::Hold) && tapped;
            self.just_released[index] = was_pressed && !pressed;
            self.values[index] = value;
            self.holds_started[index] = false;
        }
        self.look = std::mem::take(&mut self.pending_look);
    }

    /// Hold an action at an analog strength from 0 to 1 until changed, as a
    /// stick would. Zero ends the hold. It applies from the next update.
    pub fn hold(&mut self, action: ActionId, strength: f32) -> Result<(), StrengthOutOfRange> {
        if !valid_strength(strength) {
            return Err(StrengthOutOfRange(strength));
        }
        let index = action.0;
        self.holds_started[index] |= self.holds[index] == 0. && strength > 0.;
        self.holds[index] = strength;
        Ok(())
    }

    /// End every analog hold from the next update.
    pub fn end_holds(&mut self) {
        self.holds.fill(0.);
        self.holds_started.fill(false);
    }

    /// Ask to turn the view by `[yaw left, pitch up]` degrees in the next
    /// update. Turns asked for before one update add up.
    pub fn turn(&mut self, degrees: [f32; 2]) {
        self.pending_look[0] += degrees[0];
        self.pending_look[1] += degrees[1];
    }

    /// Switch off every toggled action from the next update, for example
    /// when the player's character is suspended or dies. Held bindings are
    /// unaffected.
    pub fn end_toggles(&mut self) {
        self.toggles.fill(Toggle::Off);
    }

    /// Release every action, for example when the window loses focus.
    /// Held actions report `just_released` until the next update. Analog
    /// holds, toggles and look turns end too.
    pub fn release_all(&mut self) {
        for index in 0..self.pressed.len() {
            self.just_released[index] = self.pressed[index];
            self.pressed[index] = false;
            self.just_pressed[index] = false;
            self.values[index] = 0.;
        }
        self.end_holds();
        self.end_toggles();
        self.pending_look = [0.; 2];
        self.look = [0.; 2];
    }

    pub fn pressed(&self, action: ActionId) -> bool {
        self.pressed[action.0]
    }

    pub fn just_pressed(&self, action: ActionId) -> bool {
        self.just_pressed[action.0]
    }

    pub fn just_released(&self, action: ActionId) -> bool {
        self.just_released[action.0]
    }

    /// The action's value this frame: 1 for a held binding, an analog
    /// hold's strength, or 0.
    pub fn value(&self, action: ActionId) -> f32 {
        self.values[action.0]
    }

    /// -1 to 1 from a pair of opposing actions, such as move left and right.
    pub fn axis(&self, negative: ActionId, positive: ActionId) -> f32 {
        (self.value(positive) - self.value(negative)).clamp(-1., 1.)
    }

    /// The view turn asked for this frame, `[yaw left, pitch up]` in
    /// degrees. Games add it to their view as they would a player's look.
    pub fn look_degrees(&self) -> [f32; 2] {
        self.look
    }
}

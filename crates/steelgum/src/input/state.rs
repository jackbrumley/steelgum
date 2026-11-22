//! Per-frame action state resolved from physical input.

use super::{ActionId, Binding, ContextId, Input, InputMap};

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
}

impl ActionState {
    pub fn new(map: &InputMap, context: ContextId) -> Self {
        let count = map.bindings.len();
        Self {
            context,
            pressed: vec![false; count],
            just_pressed: vec![false; count],
            just_released: vec![false; count],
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
            let (pressed, tapped) = if live(action) {
                map.bindings(action)
                    .iter()
                    .filter(|binding| effective(binding))
                    .fold((false, false), |(pressed, tapped), binding| {
                        (
                            pressed || source.pressed(binding.input),
                            tapped || source.just_pressed(binding.input),
                        )
                    })
            } else {
                (false, false)
            };
            self.pressed[index] = pressed;
            self.just_pressed[index] = !was_pressed && tapped;
            self.just_released[index] = was_pressed && !pressed;
        }
    }

    /// Release every action, for example when the window loses focus.
    /// Held actions report `just_released` until the next update.
    pub fn release_all(&mut self) {
        for index in 0..self.pressed.len() {
            self.just_released[index] = self.pressed[index];
            self.pressed[index] = false;
            self.just_pressed[index] = false;
        }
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

    /// -1, 0 or 1 from a pair of opposing actions, such as move left and right.
    pub fn axis(&self, negative: ActionId, positive: ActionId) -> f32 {
        f32::from(self.pressed(positive)) - f32::from(self.pressed(negative))
    }
}

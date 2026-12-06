//! Authored input actions: stable action IDs with default bindings, grouped
//! into contexts, and the player's rebinding on top of them.
//!
//! Games ask whether an action is pressed rather than reading a key. The
//! project manifest owns the default bindings. A player's changes live in a
//! separate settings file that never enters the project.

mod binding;
mod player;
mod state;

pub use binding::{Binding, BindingError, Input, KEY_NAMES, Key, Modifiers, MouseButton, Wheel};
pub use player::{
    BindingMode, PLAYER_BINDINGS_FILE, PlayerAction, PlayerBindingIssue, PlayerBindings,
    PlayerBindingsError, SET_MODE_COMMAND, SetModeRequest,
};
pub use state::{ActionState, InputSource, StrengthOutOfRange, valid_strength};

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::identity::Uuid;

pub const MAX_INPUT_ACTIONS: usize = 256;
pub const MAX_INPUT_CONTEXTS: usize = 32;
pub const MAX_BINDINGS_PER_ACTION: usize = 4;
const MAX_LABEL_LENGTH: usize = 48;

/// The `input` section of `steelgum.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputConfig {
    pub contexts: Vec<InputContext>,
    pub actions: Vec<InputAction>,
}

/// A situation in which a set of actions is live, such as on foot or in a
/// menu. An action in a parent context is also live in each child context.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-steelgum-record" = "input_context"))]
pub struct InputContext {
    /// The context's label, unique in the project. Game code looks a
    /// context up by it.
    pub id: String,
    pub uuid: Uuid,
    pub label: String,
    /// The UUID of the parent context, declared before this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "input_context"))]
    pub parent: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-steelgum-record" = "input_action"))]
pub struct InputAction {
    /// The action's label, unique in the project. Game code looks an
    /// action up by it.
    pub id: String,
    pub uuid: Uuid,
    pub label: String,
    /// The UUID of the context the action belongs to.
    #[schemars(extend("x-steelgum-ref" = "input_context"))]
    pub context: Uuid,
    pub bindings: Vec<Binding>,
    /// How the bindings press the action unless the player chose otherwise.
    pub mode: BindingMode,
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum InputMapError {
    #[error(
        "input declares more than {MAX_INPUT_CONTEXTS} contexts or {MAX_INPUT_ACTIONS} actions"
    )]
    TooMany,
    #[error(
        "input context {0:?} needs a stable ID and a label of 1 to {MAX_LABEL_LENGTH} characters"
    )]
    InvalidContext(String),
    #[error("input context {0:?} is declared twice")]
    DuplicateContext(String),
    #[error("input context {context:?} names parent {parent}, which is not declared before it")]
    UnknownParent { context: String, parent: Uuid },
    #[error(
        "input action {0:?} needs a stable ID and a label of 1 to {MAX_LABEL_LENGTH} characters"
    )]
    InvalidAction(String),
    #[error("input action {0:?} is declared twice")]
    DuplicateAction(String),
    #[error("input action {action:?} names undeclared context {context}")]
    UnknownContext { action: String, context: Uuid },
    #[error("input action {0:?} has more than {MAX_BINDINGS_PER_ACTION} bindings")]
    TooManyBindings(String),
    #[error("input action {action:?} lists binding {binding} twice")]
    RepeatedBinding { action: String, binding: Binding },
    #[error(
        "binding {binding} triggers both {first:?} and {second:?}, whose contexts can be live together"
    )]
    Conflict {
        binding: Binding,
        first: String,
        second: String,
    },
    #[error("unknown input action {0:?}")]
    UnknownActionId(String),
    #[error("unknown input context {0:?}")]
    UnknownContextId(String),
}

/// A validated handle to an action, resolved once from its stable ID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ActionId(usize);

/// A validated handle to a context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContextId(usize);

/// The authored actions with the bindings currently in effect.
#[derive(Clone, Debug)]
pub struct InputMap {
    authored: InputConfig,
    bindings: Vec<Vec<Binding>>,
    /// How each action's bindings press it: the authored mode or the player's.
    modes: Vec<BindingMode>,
    action_contexts: Vec<usize>,
    parents: Vec<Option<usize>>,
}

impl InputConfig {
    pub fn validate(&self) -> Result<(), InputMapError> {
        InputMap::new(self.clone()).map(drop)
    }
}

impl InputMap {
    /// Validate authored input data and start from its default bindings.
    pub fn new(authored: InputConfig) -> Result<Self, InputMapError> {
        if authored.contexts.len() > MAX_INPUT_CONTEXTS
            || authored.actions.len() > MAX_INPUT_ACTIONS
        {
            return Err(InputMapError::TooMany);
        }
        let mut parents = Vec::with_capacity(authored.contexts.len());
        for (index, context) in authored.contexts.iter().enumerate() {
            if !crate::identity::valid_label(&context.id) || !valid_label(&context.label) {
                return Err(InputMapError::InvalidContext(context.id.clone()));
            }
            let earlier = &authored.contexts[..index];
            if earlier.iter().any(|other| other.id == context.id) {
                return Err(InputMapError::DuplicateContext(context.id.clone()));
            }
            // Requiring parents to come first keeps the hierarchy acyclic.
            let parent = context
                .parent
                .as_ref()
                .map(|parent| {
                    earlier
                        .iter()
                        .position(|other| other.uuid == *parent)
                        .ok_or_else(|| InputMapError::UnknownParent {
                            context: context.id.clone(),
                            parent: *parent,
                        })
                })
                .transpose()?;
            parents.push(parent);
        }
        let mut ids = HashSet::new();
        let mut action_contexts = Vec::with_capacity(authored.actions.len());
        for action in &authored.actions {
            if !crate::identity::valid_label(&action.id) || !valid_label(&action.label) {
                return Err(InputMapError::InvalidAction(action.id.clone()));
            }
            if !ids.insert(action.id.as_str()) {
                return Err(InputMapError::DuplicateAction(action.id.clone()));
            }
            let context = authored
                .contexts
                .iter()
                .position(|context| context.uuid == action.context)
                .ok_or_else(|| InputMapError::UnknownContext {
                    action: action.id.clone(),
                    context: action.context,
                })?;
            action_contexts.push(context);
        }
        let bindings = authored
            .actions
            .iter()
            .map(|action| action.bindings.clone())
            .collect();
        let modes = authored.actions.iter().map(|action| action.mode).collect();
        let map = Self {
            authored,
            bindings,
            modes,
            action_contexts,
            parents,
        };
        for index in 0..map.bindings.len() {
            map.check_action(index)?;
        }
        Ok(map)
    }

    pub fn authored(&self) -> &InputConfig {
        &self.authored
    }

    /// The action with this label, its `id` in the manifest, as routes,
    /// profiles and games name it.
    pub fn action_by_label(&self, id: &str) -> Result<ActionId, InputMapError> {
        self.authored
            .actions
            .iter()
            .position(|action| action.id == id)
            .map(ActionId)
            .ok_or_else(|| InputMapError::UnknownActionId(id.to_owned()))
    }

    /// The action with this UUID, as scene data names it.
    pub fn action_by_uuid(&self, uuid: Uuid) -> Result<ActionId, InputMapError> {
        self.authored
            .actions
            .iter()
            .position(|action| action.uuid == uuid)
            .map(ActionId)
            .ok_or_else(|| InputMapError::UnknownActionId(uuid.to_string()))
    }

    pub fn context(&self, id: &str) -> Result<ContextId, InputMapError> {
        self.authored
            .contexts
            .iter()
            .position(|context| context.id == id)
            .map(ContextId)
            .ok_or_else(|| InputMapError::UnknownContextId(id.to_owned()))
    }

    /// Every action with its handle, in authored order.
    pub fn actions(&self) -> impl Iterator<Item = (ActionId, &InputAction)> {
        self.authored
            .actions
            .iter()
            .enumerate()
            .map(|(index, action)| (ActionId(index), action))
    }

    /// The bindings in effect, including the player's changes.
    pub fn bindings(&self, action: ActionId) -> &[Binding] {
        &self.bindings[action.0]
    }

    pub fn is_default(&self, action: ActionId) -> bool {
        self.bindings[action.0] == self.authored.actions[action.0].bindings
            && self.modes[action.0] == self.authored.actions[action.0].mode
    }

    /// Replace an action's bindings, rejecting a conflict with any action that
    /// can be live at the same time. The map is unchanged on error.
    pub fn rebind(
        &mut self,
        action: ActionId,
        bindings: Vec<Binding>,
    ) -> Result<(), InputMapError> {
        let previous = std::mem::replace(&mut self.bindings[action.0], bindings);
        let checked = self.check_action(action.0);
        if checked.is_err() {
            self.bindings[action.0] = previous;
        }
        checked
    }

    pub fn reset(&mut self, action: ActionId) {
        self.bindings[action.0] = self.authored.actions[action.0].bindings.clone();
        self.modes[action.0] = self.authored.actions[action.0].mode;
    }

    /// Whether an action belongs to the given context or one of its parents.
    pub fn is_live(&self, action: ActionId, context: ContextId) -> bool {
        self.contains(self.action_contexts[action.0], context.0)
    }

    fn contains(&self, ancestor: usize, mut context: usize) -> bool {
        loop {
            if context == ancestor {
                return true;
            }
            match self.parents[context] {
                Some(parent) => context = parent,
                None => return false,
            }
        }
    }

    fn overlaps(&self, first: usize, second: usize) -> bool {
        let (first, second) = (self.action_contexts[first], self.action_contexts[second]);
        self.contains(first, second) || self.contains(second, first)
    }

    fn check_action(&self, index: usize) -> Result<(), InputMapError> {
        let action = &self.authored.actions[index];
        let bindings = &self.bindings[index];
        if bindings.len() > MAX_BINDINGS_PER_ACTION {
            return Err(InputMapError::TooManyBindings(action.id.clone()));
        }
        for (position, binding) in bindings.iter().enumerate() {
            if bindings[..position].contains(binding) {
                return Err(InputMapError::RepeatedBinding {
                    action: action.id.clone(),
                    binding: *binding,
                });
            }
            let conflict = (0..self.bindings.len()).find(|&other| {
                other != index
                    && self.bindings[other].contains(binding)
                    && self.overlaps(index, other)
            });
            if let Some(other) = conflict {
                let mut names = [action.id.clone(), self.authored.actions[other].id.clone()];
                names.sort();
                let [first, second] = names;
                return Err(InputMapError::Conflict {
                    binding: *binding,
                    first,
                    second,
                });
            }
        }
        Ok(())
    }
}

fn valid_label(label: &str) -> bool {
    !label.trim().is_empty()
        && label.chars().count() <= MAX_LABEL_LENGTH
        && !label.chars().any(char::is_control)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod toggle_tests;

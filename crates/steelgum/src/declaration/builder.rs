//! Builds a game declaration from Rust types, so a game never writes its
//! declaration as JSON by hand.

use std::marker::PhantomData;

use schemars::JsonSchema;

use super::{
    CommandDeclaration, DeclarationError, GameDeclaration, ParameterDeclaration, StateDeclaration,
    ToolDeclaration, ToolTier, problem,
};
use crate::object_properties::PropertyDefinition;

/// A published state value's key and Rust type.
///
/// Declare each key once as a constant and use it both to declare the value
/// and to publish it, so the key, its type and its schema cannot drift apart:
///
/// ```
/// use steelgum::declaration::StateKey;
/// const PLAYER_POSITION: StateKey<[f32; 3]> =
///     StateKey::new("player.position", "The player's feet in world space, in metres.");
/// ```
pub struct StateKey<T> {
    key: &'static str,
    description: &'static str,
    value: PhantomData<fn() -> T>,
}

impl<T> StateKey<T> {
    pub const fn new(key: &'static str, description: &'static str) -> Self {
        Self {
            key,
            description,
            value: PhantomData,
        }
    }

    pub const fn key(&self) -> &'static str {
        self.key
    }

    pub const fn description(&self) -> &'static str {
        self.description
    }
}

impl<T> Clone for StateKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for StateKey<T> {}

impl<T> std::fmt::Debug for StateKey<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_tuple("StateKey").field(&self.key).finish()
    }
}

/// A game command's name and the Rust type of its arguments.
///
/// Declare each command once as a constant and use it both to declare the
/// command and to read it when the runner delivers it, so the name, the
/// arguments' type and their schema cannot drift apart:
///
/// ```
/// use steelgum::declaration::CommandKey;
/// const EQUIP: CommandKey<String> = CommandKey::new("equip", "Equip the named item.");
/// ```
pub struct CommandKey<T> {
    name: &'static str,
    description: &'static str,
    arguments: PhantomData<fn() -> T>,
}

impl<T> CommandKey<T> {
    pub const fn new(name: &'static str, description: &'static str) -> Self {
        Self {
            name,
            description,
            arguments: PhantomData,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }

    pub const fn description(&self) -> &'static str {
        self.description
    }
}

impl<T> Clone for CommandKey<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for CommandKey<T> {}

impl<T> std::fmt::Debug for CommandKey<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_tuple("CommandKey")
            .field(&self.name)
            .finish()
    }
}

/// Collects a declaration section by section and checks it in [`Self::build`].
#[derive(Debug)]
pub struct DeclarationBuilder {
    declaration: GameDeclaration,
    /// State keys and commands declared twice, as pointers, reported by
    /// `build` with every other problem.
    repeated: Vec<String>,
}

impl Default for DeclarationBuilder {
    fn default() -> Self {
        Self {
            declaration: GameDeclaration {
                version: super::DECLARATION_VERSION,
                ..GameDeclaration::default()
            },
            repeated: Vec::new(),
        }
    }
}

/// The JSON Schema of a Rust type, as the kind registry derives it.
fn schema_of<T: JsonSchema>() -> serde_json::Value {
    schemars::schema_for!(T).to_value()
}

impl DeclarationBuilder {
    /// The runner renders captures without a window.
    pub fn offscreen(&mut self, offscreen: bool) -> &mut Self {
        self.declaration.capture.offscreen = offscreen;
        self
    }

    /// An extra capture shot field, such as a camera view choice.
    pub fn shot_field(&mut self, field: PropertyDefinition) -> &mut Self {
        self.declaration.shot_fields.push(field);
        self
    }

    /// A named point an orbit shot can centre on.
    pub fn orbit_target(&mut self, id: &str) -> &mut Self {
        self.declaration.capture.orbit_targets.push(id.to_owned());
        self
    }

    /// A motion a pose shot can hold at a fixed phase.
    pub fn motion(&mut self, id: &str) -> &mut Self {
        self.declaration.capture.motions.push(id.to_owned());
        self
    }

    /// A state value the game publishes, with the schema of its type.
    pub fn state<T: JsonSchema>(&mut self, key: StateKey<T>) -> &mut Self {
        let declared = StateDeclaration {
            description: key.description().to_owned(),
            schema: schema_of::<T>(),
        };
        if self
            .declaration
            .state
            .insert(key.key().to_owned(), declared)
            .is_some()
        {
            self.repeated.push(format!("/state/{}", key.key()));
        }
        self
    }

    /// A command a route step can issue, whose arguments are a `T`.
    pub fn command<T: JsonSchema>(&mut self, key: CommandKey<T>) -> &mut Self {
        let declared = CommandDeclaration {
            description: key.description().to_owned(),
            schema: schema_of::<T>(),
        };
        if self
            .declaration
            .commands
            .insert(key.name().to_owned(), declared)
            .is_some()
        {
            self.repeated.push(format!("/commands/{}", key.name()));
        }
        self
    }

    /// A sound event the game emits, or a pattern of them such as
    /// `weapon.*.shot`. The project's sound banks must define each one.
    pub fn sound(&mut self, pattern: &str) -> &mut Self {
        self.declaration.sounds.push(pattern.to_owned());
        self
    }

    /// Reserved for the planned clip export: a parameter of type `T`.
    pub fn clip_parameter<T: JsonSchema>(
        &mut self,
        id: &str,
        label: &str,
        description: &str,
    ) -> &mut Self {
        self.declaration.clip_parameters.push(ParameterDeclaration {
            id: id.to_owned(),
            label: label.to_owned(),
            description: description.to_owned(),
            schema: schema_of::<T>(),
        });
        self
    }

    /// Reserved for game tools: a tool whose arguments are a `T`.
    pub fn tool<T: JsonSchema>(
        &mut self,
        id: &str,
        label: &str,
        description: &str,
        tier: ToolTier,
    ) -> &mut Self {
        self.declaration.tools.push(ToolDeclaration {
            id: id.to_owned(),
            label: label.to_owned(),
            description: description.to_owned(),
            tier,
            input: schema_of::<T>(),
        });
        self
    }

    /// The checked declaration.
    pub fn build(&self) -> Result<GameDeclaration, DeclarationError> {
        let mut problems: Vec<_> = self
            .repeated
            .iter()
            .map(|pointer| problem(pointer, "is declared twice"))
            .collect();
        problems.extend(self.declaration.problems());
        if problems.is_empty() {
            Ok(self.declaration.clone())
        } else {
            Err(DeclarationError { problems })
        }
    }
}

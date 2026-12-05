//! The game declaration: everything a game tells Steelgum about itself.
//!
//! A game runner prints its declaration as JSON when started with
//! [`DESCRIBE_FLAG`]. It is the one place a game states:
//!
//! - `shot_fields` and `capture`: the extra capture shot fields it reads, the
//!   points an orbit can frame and the motions a pose can hold;
//! - `state`: the values it publishes while it runs, each with a JSON Schema,
//!   which capture results and playtest reports return and routes assert on;
//! - `commands`: the game's own commands a playtest route step can issue,
//!   such as `equip`, each with a JSON Schema for its arguments;
//! - `sounds`: the sound events it emits, as exact IDs or patterns such as
//!   `weapon.*.shot`, which the project's sound banks must define;
//! - `clip_parameters`: reserved for the planned clip export;
//! - `tools`: reserved for game tools, the escape hatch for work no engine
//!   tool covers yet.
//!
//! Games build it with [`DeclarationBuilder`] from Rust types, so each schema
//! is derived with schemars in the style of the document kind registry.
//! The runner capture interface, version 2, is the declaration's
//! predecessor: [`GameDeclaration::from_capture_interface`] reads it as a
//! declaration with no state. See docs/architecture.md.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::capture::{CaptureInterface, SHOT_LIST_VERSION, engine_shot_field};
use crate::identity::valid_label;
use crate::json_schema::{Problem, check_schema, validate};
use crate::object_properties::{PropertyDefinition, validate_definitions};
use steelgum_platform::error_chain::ErrorChain;

mod builder;

pub use builder::{CommandKey, DeclarationBuilder, StateKey};

/// The declaration format this Steelgum reads and writes.
pub const DECLARATION_VERSION: u32 = 1;
/// The runner prints its declaration as JSON on stdout and exits.
pub const DESCRIBE_FLAG: &str = "--describe";
/// State keys one game may declare.
pub const MAX_STATE_KEYS: usize = 256;
/// Characters in a state key.
pub const MAX_STATE_KEY_LENGTH: usize = 64;
/// Clip parameters or tools one game may declare.
pub const MAX_ENTRIES: usize = 64;
const MAX_LABEL_LENGTH: usize = 48;
const MAX_DESCRIPTION_LENGTH: usize = 240;

/// What a game publishes and accepts. See the module documentation.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GameDeclaration {
    pub version: u32,
    /// What the game's capture mode can do besides its shot fields.
    #[serde(default)]
    pub capture: CaptureDeclaration,
    /// Extra capture shot fields the game reads, such as a camera `view`.
    #[serde(default)]
    pub shot_fields: Vec<PropertyDefinition>,
    /// Values the game publishes while it runs, by key, such as `player.position`.
    #[serde(default)]
    pub state: BTreeMap<String, StateDeclaration>,
    /// Commands a playtest route step can issue to the game, by name, such as `equip`.
    #[serde(default)]
    pub commands: BTreeMap<String, CommandDeclaration>,
    /// Sound events the game emits: exact IDs such as `door.open`, or
    /// patterns where `*` stands for one stable ID, such as `weapon.*.shot`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sounds: Vec<String>,
    /// Reserved for the planned clip export: the parameters a clip request takes.
    #[serde(default)]
    pub clip_parameters: Vec<ParameterDeclaration>,
    /// Reserved for game tools that no engine tool covers yet.
    #[serde(default)]
    pub tools: Vec<ToolDeclaration>,
}

/// Capture abilities other than shot fields.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureDeclaration {
    /// The runner renders captures into an image without opening a window.
    #[serde(default)]
    pub offscreen: bool,
    /// Named points an orbit can centre on, such as `feet` or `hands`.
    #[serde(default)]
    pub orbit_targets: Vec<String>,
    /// Motions a shot's `pose` can hold at a fixed phase, such as `walk`.
    #[serde(default)]
    pub motions: Vec<String>,
}

/// One published state value.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StateDeclaration {
    /// What the value means, for agents writing assertions.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The JSON Schema every published value matches.
    pub schema: Value,
}

/// One game command a route step can issue.
///
/// Commands are moves a player makes through the game's own rules that no
/// input action covers, such as choosing a loadout at an arsenal. They are
/// not game tools: a tool is an agent's escape hatch with a permission
/// tier, called from MCP, while a command is part of play, delivered at a
/// fixed tick so a route replays the same way every time.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDeclaration {
    /// What the command does, for agents writing routes.
    pub description: String,
    /// The JSON Schema every issued command's `arguments` match.
    pub schema: Value,
}

/// A typed parameter, such as one a clip export would take.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ParameterDeclaration {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub schema: Value,
}

/// A game tool, declared but not yet callable.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ToolDeclaration {
    pub id: String,
    pub label: String,
    pub description: String,
    pub tier: ToolTier,
    /// The JSON Schema of the tool's arguments.
    pub input: Value,
}

/// How far a game tool reaches, matching the agent permission choices.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolTier {
    /// Reads project data or a running game.
    Read,
    /// Changes authored project data.
    EditData,
    /// Acts in a running game.
    ActLive,
}

/// Why a declaration is not valid, each problem at a JSON Pointer.
#[derive(Clone, Debug, PartialEq)]
pub struct DeclarationError {
    pub problems: Vec<Problem>,
}

impl std::fmt::Display for DeclarationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "the game declaration is not valid:")?;
        for problem in &self.problems {
            write!(formatter, "\n{problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for DeclarationError {}

fn problem(pointer: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        pointer: pointer.into(),
        message: message.into(),
    }
}

impl GameDeclaration {
    /// Read and check the JSON a runner printed for [`DESCRIBE_FLAG`].
    pub fn parse(text: &str) -> Result<Self, DeclarationError> {
        let fail = |pointer: &str, message: String| DeclarationError {
            problems: vec![problem(pointer, message)],
        };
        let value: Value = serde_json::from_str(text.trim())
            .map_err(|error| fail("", format!("not valid JSON: {}", ErrorChain(&error))))?;
        match value.get("version").and_then(Value::as_u64) {
            Some(version) if version == u64::from(DECLARATION_VERSION) => {}
            Some(version) if version > u64::from(DECLARATION_VERSION) => {
                return Err(fail(
                    "/version",
                    format!(
                        "version {version} is newer than this Steelgum reads ({DECLARATION_VERSION}). Update Steelgum"
                    ),
                ));
            }
            _ => {
                return Err(fail(
                    "/version",
                    format!("needs version {DECLARATION_VERSION}"),
                ));
            }
        }
        let declaration: Self = serde_json::from_value(value)
            .map_err(|error| fail("", ErrorChain(&error).to_string()))?;
        let problems = declaration.problems();
        if problems.is_empty() {
            Ok(declaration)
        } else {
            Err(DeclarationError { problems })
        }
    }

    /// A version 2 capture interface as a declaration: its shot fields and
    /// capture abilities, with no published state. Steelgum reads a runner
    /// that predates [`DESCRIBE_FLAG`] this way.
    pub fn from_capture_interface(interface: CaptureInterface) -> Self {
        Self {
            version: DECLARATION_VERSION,
            capture: CaptureDeclaration {
                offscreen: interface.offscreen,
                orbit_targets: interface.orbit_targets,
                motions: interface.motions,
            },
            shot_fields: interface.shot_fields,
            ..Self::default()
        }
    }

    /// The capture interface, version 2, that this declaration implies.
    pub fn capture_interface(&self) -> CaptureInterface {
        CaptureInterface {
            version: SHOT_LIST_VERSION,
            offscreen: self.capture.offscreen,
            shot_fields: self.shot_fields.clone(),
            orbit_targets: self.capture.orbit_targets.clone(),
            motions: self.capture.motions.clone(),
            // Rigs are project data; see `CaptureInterface::rigs`.
            rigs: Vec::new(),
        }
    }

    /// Every rule the declaration breaks. Empty means it is valid.
    pub fn problems(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.version != DECLARATION_VERSION {
            problems.push(problem(
                "/version",
                format!("must be {DECLARATION_VERSION}"),
            ));
        }
        if let Err(error) = validate_definitions(&self.shot_fields) {
            problems.push(problem("/shot_fields", ErrorChain(&error).to_string()));
        }
        for (index, field) in self.shot_fields.iter().enumerate() {
            if engine_shot_field(&field.id) {
                problems.push(problem(
                    format!("/shot_fields/{index}/id"),
                    format!("{:?} is a shot field Steelgum already defines", field.id),
                ));
            }
        }
        for (list, names) in [
            ("orbit_targets", &self.capture.orbit_targets),
            ("motions", &self.capture.motions),
        ] {
            let unique: BTreeSet<_> = names.iter().collect();
            if unique.len() != names.len() || !names.iter().all(|name| valid_label(name)) {
                problems.push(problem(
                    format!("/capture/{list}"),
                    "must be unique stable IDs",
                ));
            }
        }
        self.state_problems(&mut problems);
        self.command_problems(&mut problems);
        let mut sounds = BTreeSet::new();
        for (index, pattern) in self.sounds.iter().enumerate() {
            if !crate::audio::valid_sound_pattern(pattern) || !sounds.insert(pattern) {
                problems.push(problem(
                    format!("/sounds/{index}"),
                    format!(
                        "{pattern:?} must be a unique sound event ID, stable IDs joined by dots, where * may stand for one of them"
                    ),
                ));
            }
        }
        let ids = |entries: &mut dyn Iterator<Item = (&str, &str)>, list: &str| {
            let mut seen = BTreeSet::new();
            let mut found = Vec::new();
            for (index, (id, label)) in entries.enumerate() {
                if !valid_label(id) || !seen.insert(id.to_owned()) {
                    found.push(problem(
                        format!("/{list}/{index}/id"),
                        format!("{id:?} must be a unique stable ID"),
                    ));
                }
                if !(1..=MAX_LABEL_LENGTH).contains(&label.chars().count()) {
                    found.push(problem(
                        format!("/{list}/{index}/label"),
                        format!("needs 1 to {MAX_LABEL_LENGTH} characters"),
                    ));
                }
            }
            found
        };
        problems.extend(ids(
            &mut self
                .clip_parameters
                .iter()
                .map(|entry| (entry.id.as_str(), entry.label.as_str())),
            "clip_parameters",
        ));
        problems.extend(ids(
            &mut self
                .tools
                .iter()
                .map(|entry| (entry.id.as_str(), entry.label.as_str())),
            "tools",
        ));
        for (list, count) in [
            ("clip_parameters", self.clip_parameters.len()),
            ("tools", self.tools.len()),
        ] {
            if count > MAX_ENTRIES {
                problems.push(problem(
                    format!("/{list}"),
                    format!("declares more than {MAX_ENTRIES}"),
                ));
            }
        }
        let schemas = self
            .clip_parameters
            .iter()
            .enumerate()
            .map(|(index, entry)| (format!("/clip_parameters/{index}/schema"), &entry.schema))
            .chain(
                self.tools
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| (format!("/tools/{index}/input"), &entry.input)),
            );
        for (pointer, schema) in schemas {
            if let Err(error) = check_schema(schema) {
                problems.push(problem(pointer, error));
            }
        }
        for (index, tool) in self.tools.iter().enumerate() {
            if tool.description.trim().is_empty()
                || tool.description.chars().count() > MAX_DESCRIPTION_LENGTH
            {
                problems.push(problem(
                    format!("/tools/{index}/description"),
                    format!("needs 1 to {MAX_DESCRIPTION_LENGTH} characters"),
                ));
            }
        }
        problems
    }

    fn state_problems(&self, problems: &mut Vec<Problem>) {
        if self.state.len() > MAX_STATE_KEYS {
            problems.push(problem(
                "/state",
                format!("declares more than {MAX_STATE_KEYS} keys"),
            ));
        }
        for (key, declared) in &self.state {
            let at = format!("/state/{key}");
            if !valid_state_key(key) {
                problems.push(problem(
                    &at,
                    format!(
                        "{key:?} must be stable IDs joined by dots, such as player.position, at most {MAX_STATE_KEY_LENGTH} characters"
                    ),
                ));
            }
            if declared.description.chars().count() > MAX_DESCRIPTION_LENGTH {
                problems.push(problem(
                    format!("{at}/description"),
                    format!("must be at most {MAX_DESCRIPTION_LENGTH} characters"),
                ));
            }
            if let Err(error) = check_schema(&declared.schema) {
                problems.push(problem(format!("{at}/schema"), error));
            }
        }
    }

    fn command_problems(&self, problems: &mut Vec<Problem>) {
        if self.commands.len() > MAX_ENTRIES {
            problems.push(problem(
                "/commands",
                format!("declares more than {MAX_ENTRIES}"),
            ));
        }
        for (name, declared) in &self.commands {
            let at = format!("/commands/{name}");
            if !valid_label(name) {
                problems.push(problem(
                    &at,
                    format!("{name:?} must be a stable ID, such as equip"),
                ));
            }
            if declared.description.trim().is_empty()
                || declared.description.chars().count() > MAX_DESCRIPTION_LENGTH
            {
                problems.push(problem(
                    format!("{at}/description"),
                    format!("needs 1 to {MAX_DESCRIPTION_LENGTH} characters"),
                ));
            }
            if let Err(error) = check_schema(&declared.schema) {
                problems.push(problem(format!("{at}/schema"), error));
            }
        }
    }

    /// Check a command's arguments against its declaration. Each problem's
    /// pointer is inside the arguments, as in `/primary/weapon`.
    pub fn check_command(&self, name: &str, arguments: &Value) -> Result<(), Vec<Problem>> {
        let Some(declared) = self.commands.get(name) else {
            let names: Vec<_> = self.commands.keys().map(String::as_str).collect();
            return Err(vec![problem(
                "",
                format!(
                    "{name:?} is not a command this game declares; it declares {}",
                    if names.is_empty() {
                        "none".to_owned()
                    } else {
                        names.join(", ")
                    }
                ),
            )]);
        };
        validate(&declared.schema, arguments)
    }

    /// Check published state values against their declarations. Each
    /// problem's pointer starts with the state key, as in `/player.position/0`.
    pub fn check_state(&self, values: &Map<String, Value>) -> Vec<Problem> {
        let mut problems = Vec::new();
        for (key, value) in values {
            let Some(declared) = self.state.get(key) else {
                problems.push(problem(
                    format!("/{key}"),
                    "is not a state key this game declares",
                ));
                continue;
            };
            if let Err(found) = validate(&declared.schema, value) {
                problems.extend(found.into_iter().map(|found| Problem {
                    pointer: format!("/{key}{}", found.pointer),
                    message: found.message,
                }));
            }
        }
        problems
    }

    /// One object schema for all published state, for forms and validation.
    pub fn state_schema(&self) -> Value {
        let properties: Map<String, Value> = self
            .state
            .iter()
            .map(|(key, declared)| {
                let mut schema = declared.schema.clone();
                if let Value::Object(object) = &mut schema
                    && !declared.description.is_empty()
                {
                    object.insert("description".into(), json!(declared.description));
                }
                (key.clone(), schema)
            })
            .collect();
        json!({"type": "object", "additionalProperties": false, "properties": properties})
    }

    /// One object schema for the game's own shot fields.
    pub fn shot_fields_schema(&self) -> Value {
        let properties: Map<String, Value> = self
            .shot_fields
            .iter()
            .map(|field| (field.id.clone(), field.value_schema()))
            .collect();
        json!({"type": "object", "properties": properties})
    }

    /// The declaration with the schemas tools render forms from.
    pub fn describe(&self) -> Value {
        json!({
            "declaration": self,
            "state_schema": self.state_schema(),
            "shot_fields_schema": self.shot_fields_schema(),
        })
    }

    /// The JSON Schema of the declaration document itself.
    pub fn schema() -> Value {
        schemars::schema_for!(GameDeclaration).to_value()
    }
}

/// Stable IDs joined by dots, such as `player.position` or `doors-opened`.
pub fn valid_state_key(key: &str) -> bool {
    key.len() <= MAX_STATE_KEY_LENGTH && key.split('.').all(valid_label)
}

#[cfg(test)]
mod tests;

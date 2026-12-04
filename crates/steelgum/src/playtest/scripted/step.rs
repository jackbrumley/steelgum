//! One step of a scripted route: what it holds, turns and issues for its
//! ticks, and the checks on those before the game runs.
//!
//! ```json
//! {"ticks": 30, "actions": ["sprint"],
//!  "analog": {"move-forward": 0.6, "move-left": 1},
//!  "turn_degrees": [90, -10],
//!  "commands": [{"command": "equip", "arguments": {"primary": "rifle"}}]}
//! ```
//!
//! `actions` press at full strength. `analog` holds actions at a strength
//! above 0 and at most 1, as a stick would; an axis is a pair of opposing
//! actions, so a movement `[x, y]` is the values of two pairs.
//! `turn_degrees` turns the view `[yaw left, pitch up]` evenly over the
//! step's ticks through the input system's look turn. `commands` are
//! issued once, at the step's first tick, to the game's declared commands.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::Expectation;
use crate::declaration::GameDeclaration;
use crate::identity::valid_label;
use crate::input::valid_strength;
use crate::json_schema::Problem;

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RouteStep {
    /// Fixed simulation ticks to hold the actions for.
    pub ticks: u32,
    /// Input action IDs from the project's `input` section, held at full
    /// strength. Empty waits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    /// Input action IDs held at an analog strength above 0 and at most 1.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub analog: BTreeMap<String, f32>,
    /// The view turn over the whole step, `[yaw left, pitch up]` in
    /// degrees, spread evenly over its ticks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_degrees: Option<[f32; 2]>,
    /// Game commands issued at the step's first tick, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<StepCommand>,
    /// Tested once the step's last tick has run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<Expectation>,
}

/// One declared game command and its arguments.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StepCommand {
    /// A command name from the game declaration's `commands`.
    pub command: String,
    /// Arguments matching the command's declared schema.
    pub arguments: Value,
}

fn problem(pointer: String, message: impl Into<String>) -> Problem {
    Problem {
        pointer,
        message: message.into(),
    }
}

impl RouteStep {
    /// The view turn for the step's tick `index`, counted from zero. The
    /// shares add up to `turn_degrees` exactly on the last tick.
    pub fn turn_at(&self, index: u32) -> [f32; 2] {
        let Some(turn) = self.turn_degrees else {
            return [0.; 2];
        };
        let ticks = self.ticks.max(1) as f32;
        let done = |count: u32| (count.min(self.ticks) as f32) / ticks;
        let share = done(index + 1) - done(index);
        [turn[0] * share, turn[1] * share]
    }

    /// Rules that need no game: tick counts, strengths, turns and command names.
    /// `at` is the step's JSON Pointer, such as `/steps/0`.
    pub(super) fn shape_problems(&self, at: &str) -> Vec<Problem> {
        let mut problems = Vec::new();
        if self.ticks == 0 {
            problems.push(problem(format!("{at}/ticks"), "needs at least one tick"));
        }
        for (action, strength) in &self.analog {
            let pointer = format!("{at}/analog/{action}");
            if !valid_strength(*strength) || *strength == 0. {
                problems.push(problem(
                    pointer,
                    format!(
                        "{strength} must be above 0 and at most 1; leave the action out to release it"
                    ),
                ));
            } else if self.actions.contains(action) {
                problems.push(problem(
                    pointer,
                    format!("{action:?} is also in actions, which hold it at full strength"),
                ));
            }
        }
        if let Some(turn) = self.turn_degrees
            && !turn.iter().all(|degrees| degrees.is_finite())
        {
            problems.push(problem(
                format!("{at}/turn_degrees"),
                "must be two finite numbers of degrees",
            ));
        }
        for (index, command) in self.commands.iter().enumerate() {
            if !valid_label(&command.command) {
                problems.push(problem(
                    format!("{at}/commands/{index}/command"),
                    format!("{:?} must be a stable ID, such as equip", command.command),
                ));
            }
        }
        problems
    }

    /// Rules that need the game: known input actions, declared commands and
    /// arguments that fit their schemas.
    pub(super) fn game_problems(
        &self,
        at: &str,
        declaration: &GameDeclaration,
        known_action: &impl Fn(&str) -> bool,
    ) -> Vec<Problem> {
        let unknown = |action: &str| {
            format!("{action:?} is not an input action in the project's input section")
        };
        let mut problems = Vec::new();
        for (index, action) in self.actions.iter().enumerate() {
            if !known_action(action) {
                problems.push(problem(format!("{at}/actions/{index}"), unknown(action)));
            }
        }
        for action in self.analog.keys() {
            if !known_action(action) {
                problems.push(problem(format!("{at}/analog/{action}"), unknown(action)));
            }
        }
        for (index, command) in self.commands.iter().enumerate() {
            let pointer = format!("{at}/commands/{index}");
            let Err(found) = declaration.check_command(&command.command, &command.arguments)
            else {
                continue;
            };
            if declaration.commands.contains_key(&command.command) {
                problems.extend(found.into_iter().map(|found| {
                    problem(
                        format!("{pointer}/arguments{}", found.pointer),
                        found.message,
                    )
                }));
            } else {
                problems.extend(
                    found
                        .into_iter()
                        .map(|found| problem(format!("{pointer}/command"), found.message)),
                );
            }
        }
        problems
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;

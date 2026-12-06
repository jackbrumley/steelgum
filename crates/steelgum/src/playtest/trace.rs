//! The state timeline of a scripted playtest: which declared state values
//! changed at each tick, what each step applied, and steps whose input
//! changed nothing.
//!
//! A route asks for it with `"trace_state": true`, and a runner with
//! `--trace-state`. The report's `timeline` then reads:
//!
//! ```json
//! [{"tick": 1, "changed": {"door.open": false, "player.position": [0, 0.5, 4]}},
//!  {"tick": 2, "step": {"index": 0, "ticks": 45, "actions": ["move-forward"]},
//!   "changed": {"player.position": [0, 0.5, 3.9]}},
//!  {"tick": 47, "step": {"index": 1, "ticks": 1, "actions": ["fire"]},
//!   "note": "input applied for 1 tick changed no declared state; the game ignored it"}]
//! ```
//!
//! The first entry holds every value published before the route's first
//! tick. A value the game stops publishing shows as `null`. The note is
//! generic on purpose: the runner cannot know a game's reasons, only that
//! nothing it declared moved while the step's input was held.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::scripted::RouteStep;

/// One tick of the timeline.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
pub struct TraceEntry {
    pub tick: u32,
    /// The step whose first tick this is, and the input it applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<AppliedStep>,
    /// Declared state values that changed in this tick, with their new value.
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub changed: Map<String, Value>,
    /// Set on a step's last tick when its input changed no declared state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What a route step applies over its ticks.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
pub struct AppliedStep {
    /// The step's position in the route, from zero.
    pub index: usize,
    pub ticks: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub analog: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_degrees: Option<[f32; 2]>,
    /// The game commands issued at its first tick, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<String>,
}

impl AppliedStep {
    fn of(index: usize, step: &RouteStep) -> Self {
        Self {
            index,
            ticks: step.ticks,
            actions: step.actions.clone(),
            analog: step.analog.clone(),
            turn_degrees: step.turn_degrees,
            commands: step
                .commands
                .iter()
                .map(|command| command.command.clone())
                .collect(),
        }
    }

    fn applies_input(&self) -> bool {
        !self.actions.is_empty()
            || !self.analog.is_empty()
            || self.turn_degrees.is_some()
            || !self.commands.is_empty()
    }
}

/// Where the recorder is within the route.
#[derive(Debug)]
enum Phase {
    /// Between steps, or before the first.
    Idle,
    /// A step began; its details go on the next recorded tick.
    Starting(AppliedStep),
    /// A step is playing. `changes` counts its ticks that changed state.
    Playing {
        applies_input: bool,
        ticks: u32,
        changes: u32,
    },
}

/// Builds the timeline while a route plays. Call [`Self::begin_step`]
/// before a step's first tick, [`Self::record`] after every tick and
/// [`Self::end_step`] after its last.
#[derive(Debug)]
pub struct StateTrace {
    previous: Map<String, Value>,
    entries: Vec<TraceEntry>,
    phase: Phase,
}

impl StateTrace {
    /// Start from the state published before the route's first tick.
    pub fn new(tick: u32, state: &Map<String, Value>) -> Self {
        let mut entries = Vec::new();
        if !state.is_empty() {
            entries.push(TraceEntry {
                tick,
                step: None,
                changed: state.clone(),
                note: None,
            });
        }
        Self {
            previous: state.clone(),
            entries,
            phase: Phase::Idle,
        }
    }

    pub fn begin_step(&mut self, index: usize, step: &RouteStep) {
        self.phase = Phase::Starting(AppliedStep::of(index, step));
    }

    /// Note the values that changed in the tick that just ran.
    pub fn record(&mut self, tick: u32, state: &Map<String, Value>) {
        let mut changed: Map<String, Value> = state
            .iter()
            .filter(|(key, value)| self.previous.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        for key in self.previous.keys() {
            if !state.contains_key(key) {
                changed.insert(key.clone(), Value::Null);
            }
        }
        self.previous.clone_from(state);
        let step = match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Starting(step) => {
                self.phase = Phase::Playing {
                    applies_input: step.applies_input(),
                    ticks: 0,
                    changes: 0,
                };
                Some(step)
            }
            playing => {
                self.phase = playing;
                None
            }
        };
        if let Phase::Playing { ticks, changes, .. } = &mut self.phase {
            *ticks += 1;
            *changes += u32::from(!changed.is_empty());
        }
        if step.is_some() || !changed.is_empty() {
            self.entries.push(TraceEntry {
                tick,
                step,
                changed,
                note: None,
            });
        }
    }

    /// Close the step that just played; `tick` is its last.
    pub fn end_step(&mut self, tick: u32) {
        let Phase::Playing {
            applies_input: true,
            ticks,
            changes: 0,
        } = std::mem::replace(&mut self.phase, Phase::Idle)
        else {
            return;
        };
        let plural = if ticks == 1 { "" } else { "s" };
        let note = format!(
            "input applied for {ticks} tick{plural} changed no declared state; the game ignored it"
        );
        match self.entries.last_mut() {
            Some(entry) if entry.tick == tick => entry.note = Some(note),
            _ => self.entries.push(TraceEntry {
                tick,
                step: None,
                changed: Map::new(),
                note: Some(note),
            }),
        }
    }

    pub fn finish(self) -> Vec<TraceEntry> {
        self.entries
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn state(value: Value) -> Map<String, Value> {
        match value {
            Value::Object(map) => map,
            _ => panic!("state is an object"),
        }
    }

    fn step(value: Value) -> RouteStep {
        serde_json::from_value(value).expect("a step")
    }

    #[test]
    fn records_changes_step_starts_and_ignored_input() {
        let mut trace = StateTrace::new(1, &state(json!({"x": 0, "open": false})));
        trace.begin_step(0, &step(json!({"ticks": 2, "actions": ["forward"]})));
        trace.record(2, &state(json!({"x": 1, "open": false})));
        trace.record(3, &state(json!({"x": 2, "open": false})));
        trace.end_step(3);
        trace.begin_step(1, &step(json!({"ticks": 1, "actions": ["fire"]})));
        trace.record(4, &state(json!({"x": 2, "open": false})));
        trace.end_step(4);
        trace.begin_step(2, &step(json!({"ticks": 2})));
        trace.record(5, &state(json!({"x": 2})));
        trace.record(6, &state(json!({"x": 2})));
        trace.end_step(6);
        let entries = serde_json::to_value(trace.finish()).expect("JSON");
        assert_eq!(
            entries,
            json!([
                {"tick": 1, "changed": {"x": 0, "open": false}},
                {"tick": 2, "step": {"index": 0, "ticks": 2, "actions": ["forward"]},
                 "changed": {"x": 1}},
                {"tick": 3, "changed": {"x": 2}},
                {"tick": 4, "step": {"index": 1, "ticks": 1, "actions": ["fire"]},
                 "note": "input applied for 1 tick changed no declared state; the game ignored it"},
                {"tick": 5, "step": {"index": 2, "ticks": 2}, "changed": {"open": null}}
            ])
        );
    }

    #[test]
    fn a_long_ignored_step_is_noted_on_its_last_tick() {
        let mut trace = StateTrace::new(0, &state(json!({"x": 0})));
        trace.begin_step(0, &step(json!({"ticks": 3, "turn_degrees": [10, 0]})));
        for tick in 1..=3 {
            trace.record(tick, &state(json!({"x": 0})));
        }
        trace.end_step(3);
        let entries = trace.finish();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[2].tick, 3);
        assert!(
            entries[2]
                .note
                .as_deref()
                .is_some_and(|note| note.contains("3 ticks"))
        );
    }
}

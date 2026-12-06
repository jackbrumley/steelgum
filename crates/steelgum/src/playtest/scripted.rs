//! Scripted routes: input actions held for fixed ticks, view turns and
//! game commands, then expectations on the game's declared state and the
//! scene events it reported.
//!
//! A runner built with `steelgum_bevy::runner` plays these routes in the
//! real game, headless, one fixed simulation tick per frame:
//!
//! ```json
//! {"scene": "0193b0c4-7d1e-7c3a-9f2b-4a5c6d7e8f90",
//!  "steps": [{"ticks": 45, "actions": ["move-forward"],
//!             "expect": [{"state": "door.open", "equals": true}]}],
//!  "expect": [{"state": "player.position", "near": [0, 0.5, -4], "within": 0.5},
//!             {"event": "goal-reached", "object": "0193b0c4-7d1e-7c3a-9f2b-4a5c6d7e8f91"}]}
//! ```
//!
//! Scenes and objects are named by UUID. [`RouteNames`] turns them into
//! the paths and labels the game reports before anything is compared.
//!
//! A step's `expect` is tested once its last tick has run, the route's own
//! `expect` once every step has. A step can also hold actions at an analog
//! strength, turn the view and issue the game's declared commands (see
//! `step`). Game rules live in the game; these routes only drive its input,
//! issue its declared commands and read what it publishes. Every problem
//! names its place in the route as a JSON Pointer, such as
//! `/steps/0/analog/move-forward`.

use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::RouteNames;
use super::report::Assertion;
use crate::declaration::GameDeclaration;
use crate::identity::Uuid;
use crate::json_schema::{Problem, validate};
use crate::telemetry::SceneEvent;
use steelgum_platform::error_chain::ErrorChain;

mod named;
mod step;
mod transitions;

use named::Named;
pub use transitions::transition_assertion;

pub use step::{RouteStep, StepCommand};

/// The longest route, in fixed ticks: ten minutes at 60 ticks a second.
pub const MAX_ROUTE_TICKS: u32 = 36_000;
/// Relative tolerance of `equals` on numbers, so an `f32` the game
/// publishes equals the decimal the route wrote.
const NUMBER_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptedRoute {
    /// The UUID of the scene the route starts in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Uuid>,
    pub steps: Vec<RouteStep>,
    /// Tested after the last step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<Expectation>,
    /// When present, the scene transitions the route must make, in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_transitions: Option<Vec<ExpectedTransition>>,
    /// What the run loads besides the game's rules. `rules`, the default,
    /// reads no asset files; `full` loads them as play does.
    #[serde(default, skip_serializing_if = "PlaytestMode::is_rules")]
    pub mode: PlaytestMode,
    /// Add a per-tick state timeline to the report (see `playtest::trace`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trace_state: bool,
}

/// What a headless playtest loads.
///
/// Playtests draw nothing and assert only on declared state and scene
/// events, so by default they skip everything a frame or a speaker needs:
/// the game's asset files (models, textures, audio clips) are never read,
/// surface material textures are not decoded and the runner's HUD widgets
/// are not built. Rules, physics, input, scene logic, interactions, game
/// commands, state and events all run. A route whose game rules read loaded
/// asset data, such as a model's bounds or a clip's length, asks for `full`.
#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestMode {
    #[default]
    Rules,
    Full,
}

impl PlaytestMode {
    fn is_rules(&self) -> bool {
        *self == Self::Rules
    }
}

/// One test of a declared state value, or of the scene events the game reported.
///
/// Name a `state` key or an `event` kind. A state test uses one of
/// `equals`, `at_least` and `at_most` (together they make a range), or
/// `near` with `within`. An event test counts events of that kind,
/// filtered by `object` and `scene`; it passes on at least one unless a
/// count test says otherwise.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// A stable ID for comparing runs. Defaults to the key or event kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// The UUID of the scene object to inspect, or of the event's object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<Uuid>,
    /// The UUID of the scene to inspect, or of the event's scene.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub equals: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_least: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_most: Option<f64>,
    /// A number, or an array of numbers compared by Euclidean distance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
}

/// One scene transition a route expects.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedTransition {
    /// The UUIDs of the scene left, the exit crossed, the scene entered
    /// and the arrival object.
    pub from: Uuid,
    pub exit: Uuid,
    pub to: Uuid,
    pub arrival: Uuid,
}

impl ScriptedRoute {
    /// Read a route and check its shape. [`Self::check`] then checks it
    /// against the game. The error lists every problem, one per line.
    ///
    /// `text` is the route without its file header; [`Self::read`] reads a
    /// route file.
    pub fn parse(text: &str) -> Result<Self, String> {
        let body = crate::json_text::parse_value(text.as_bytes())
            .map_err(|error| ErrorChain(&error).to_string())?;
        Self::from_body(body)
    }

    /// Read a route file: its header must be current, then the route is
    /// read as [`Self::parse`] does.
    pub fn read(route: &Path, text: &str) -> Result<Self, String> {
        let body =
            super::route_body(route, text).map_err(|error| ErrorChain(&error).to_string())?;
        Self::from_body(body)
    }

    fn from_body(body: Value) -> Result<Self, String> {
        let route: Self =
            serde_json::from_value(body).map_err(|error| ErrorChain(&error).to_string())?;
        let problems = route.shape_problems();
        if problems.is_empty() {
            Ok(route)
        } else {
            let lines: Vec<_> = problems.iter().map(Problem::to_string).collect();
            Err(lines.join("\n"))
        }
    }

    fn shape_problems(&self) -> Vec<Problem> {
        let at_route = |message: String| Problem {
            pointer: String::new(),
            message,
        };
        if self.steps.is_empty() {
            return vec![Problem {
                pointer: "/steps".into(),
                message: "the route has no steps".into(),
            }];
        }
        let mut problems: Vec<_> = self
            .steps
            .iter()
            .enumerate()
            .flat_map(|(index, step)| step.shape_problems(&format!("/steps/{index}")))
            .collect();
        let total = self
            .steps
            .iter()
            .fold(0_u32, |total, step| total.saturating_add(step.ticks));
        if total > MAX_ROUTE_TICKS {
            problems.push(at_route(format!(
                "the route runs {total} ticks; the limit is {MAX_ROUTE_TICKS}"
            )));
        }
        if self.expectations().next().is_none() && self.expected_transitions.is_none() {
            problems.push(at_route(
                "the route expects nothing; add expect entries".into(),
            ));
        }
        for (at, expectation) in self.located_expectations() {
            if let Err(message) = expectation.check_shape() {
                problems.push(Problem {
                    pointer: at,
                    message,
                });
            }
        }
        problems
    }

    /// Every rule the route breaks for this game: unknown input actions,
    /// undeclared commands or arguments that break their schema, undeclared
    /// state keys and tests that do not fit a key's schema.
    pub fn check(
        &self,
        declaration: &GameDeclaration,
        known_action: impl Fn(&str) -> bool,
    ) -> Vec<Problem> {
        let mut problems: Vec<_> = self
            .steps
            .iter()
            .enumerate()
            .flat_map(|(index, step)| {
                step.game_problems(&format!("/steps/{index}"), declaration, &known_action)
            })
            .collect();
        for (at, expectation) in self.located_expectations() {
            if let Err(message) = expectation.check_against(declaration) {
                problems.push(Problem {
                    pointer: at,
                    message,
                });
            }
        }
        problems
    }

    /// Every scene and object UUID the route names that no scene file has.
    pub fn name_problems(&self, names: &RouteNames) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut scene = |pointer: String, uuid: Uuid| {
            if let Err(error) = names.scene(uuid) {
                problems.push(Problem {
                    pointer,
                    message: ErrorChain(&error).to_string(),
                });
            }
        };
        if let Some(uuid) = self.scene {
            scene("/scene".into(), uuid);
        }
        for (at, expectation) in self.located_expectations() {
            if let Some(uuid) = expectation.scene {
                scene(format!("{at}/scene"), uuid);
            }
        }
        for (index, transition) in self.expected_transitions.iter().flatten().enumerate() {
            let base = format!("/expected_transitions/{index}");
            scene(format!("{base}/from"), transition.from);
            scene(format!("{base}/to"), transition.to);
        }
        let mut object = |pointer: String, uuid: Uuid| {
            if let Err(error) = names.object(uuid) {
                problems.push(Problem {
                    pointer,
                    message: ErrorChain(&error).to_string(),
                });
            }
        };
        for (at, expectation) in self.located_expectations() {
            if let Some(uuid) = expectation.object {
                object(format!("{at}/object"), uuid);
            }
        }
        for (index, transition) in self.expected_transitions.iter().flatten().enumerate() {
            let base = format!("/expected_transitions/{index}");
            object(format!("{base}/exit"), transition.exit);
            object(format!("{base}/arrival"), transition.arrival);
        }
        problems
    }

    /// The total ticks the route plays.
    pub fn ticks(&self) -> u32 {
        self.steps.iter().map(|step| step.ticks).sum()
    }

    fn expectations(&self) -> impl Iterator<Item = &Expectation> {
        self.located_expectations()
            .map(|(_, expectation)| expectation)
    }

    fn located_expectations(&self) -> impl Iterator<Item = (String, &Expectation)> {
        let steps = self.steps.iter().enumerate().flat_map(|(step, entry)| {
            entry
                .expect
                .iter()
                .enumerate()
                .map(move |(index, expectation)| {
                    (format!("/steps/{step}/expect/{index}"), expectation)
                })
        });
        steps.chain(
            self.expect
                .iter()
                .enumerate()
                .map(|(index, expectation)| (format!("/expect/{index}"), expectation)),
        )
    }
}

impl Expectation {
    fn check_shape(&self) -> Result<(), String> {
        let near = self.near.is_some() || self.within.is_some();
        let range = self.at_least.is_some() || self.at_most.is_some();
        let tests = usize::from(self.equals.is_some()) + usize::from(range) + usize::from(near);
        match (&self.state, &self.event) {
            (Some(_), None) => {
                if tests != 1 {
                    return Err(
                        "a state test takes one of equals, at_least and at_most, or near with within"
                            .into(),
                    );
                }
                if near && !(self.near.is_some() && self.within.is_some_and(|w| w >= 0.)) {
                    return Err("near needs a non-negative within".into());
                }
            }
            (None, Some(_)) => {
                let count = self.equals.as_ref().is_none_or(|count| count.is_u64());
                if near || tests > 1 || !count {
                    return Err(
                        "an event test counts events: equals a whole number, or at_least and at_most"
                            .into(),
                    );
                }
            }
            _ => return Err("name one state key or one event kind".into()),
        }
        for bound in [self.at_least, self.at_most, self.within]
            .into_iter()
            .flatten()
        {
            if !bound.is_finite() {
                return Err("bounds must be finite numbers".into());
            }
        }
        Ok(())
    }

    fn check_against(&self, declaration: &GameDeclaration) -> Result<(), String> {
        let Some(key) = &self.state else {
            return Ok(());
        };
        let declared = declaration.state.get(key).ok_or_else(|| {
            let keys: Vec<_> = declaration.state.keys().map(String::as_str).collect();
            format!(
                "{key:?} is not a state key this game declares; it declares {}",
                if keys.is_empty() {
                    "none".to_owned()
                } else {
                    keys.join(", ")
                }
            )
        })?;
        let schema = &declared.schema;
        if let Some(expected) = &self.equals {
            validate(schema, expected).map_err(|problems| {
                format!(
                    "equals {expected} does not fit {key}: {}",
                    problems[0].message
                )
            })?;
        }
        if (self.at_least.is_some() || self.at_most.is_some()) && !is_number(schema) {
            return Err(format!(
                "at_least and at_most need a number, but {key} is not one"
            ));
        }
        if let Some(near) = &self.near {
            let fits = match near {
                Value::Number(_) => is_number(schema),
                Value::Array(items) => {
                    is_number_array(schema) && validate(schema, near).is_ok() && !items.is_empty()
                }
                _ => false,
            };
            if !fits {
                return Err(format!(
                    "near {near} must be a number or numbers in the shape of {key}"
                ));
            }
        }
        Ok(())
    }

    /// Test the state the game published and the scene events it reported
    /// so far. `tick` is the step's last tick, or `None` at the route's end.
    pub fn evaluate(
        &self,
        state: &Map<String, Value>,
        events: &[SceneEvent],
        tick: Option<u32>,
        names: &RouteNames,
    ) -> Assertion {
        let named = Named::new(self, names);
        match (&self.state, &self.event) {
            (Some(key), _) => self.evaluate_state(key, state.get(key), tick, &named),
            (None, Some(kind)) => self.evaluate_events(kind, events, tick, &named),
            // `parse` refuses this shape, so a caller built the expectation by hand.
            (None, None) => self.assertion(
                "expectation",
                false,
                "The expectation names no state key or event kind.".to_owned(),
                None,
                tick,
                &named,
            ),
        }
    }

    /// Test a state value. `observed` is `None` when the game published nothing for the key.
    fn evaluate_state(
        &self,
        key: &str,
        observed: Option<&Value>,
        tick: Option<u32>,
        named: &Named<'_>,
    ) -> Assertion {
        let passed = observed.is_some_and(|observed| self.passes(observed));
        let expected = self.describe_test();
        let seen = observed.map_or_else(|| "nothing published".to_owned(), Value::to_string);
        self.assertion(
            key,
            passed,
            format!("Expected {key} {expected}. Observed {seen}."),
            observed.cloned(),
            tick,
            named,
        )
    }

    fn evaluate_events(
        &self,
        kind: &str,
        events: &[SceneEvent],
        tick: Option<u32>,
        named: &Named<'_>,
    ) -> Assertion {
        let count = events
            .iter()
            .filter(|event| event.kind == kind)
            .filter(|event| named.matches(event))
            .count() as u64;
        let tested = self.equals.is_some() || self.at_least.is_some() || self.at_most.is_some();
        let passed = if tested {
            self.passes(&json!(count))
        } else {
            count > 0
        };
        let what = match named.object {
            Some((_, object)) => format!("{kind} events on {object}"),
            None => format!("{kind} events"),
        };
        let expected = if tested {
            self.describe_test()
        } else {
            "at least 1".to_owned()
        };
        self.assertion(
            &format!("event-{kind}"),
            passed,
            format!("Expected {what} {expected}. Observed {count}."),
            Some(json!(count)),
            tick,
            named,
        )
    }

    fn passes(&self, observed: &Value) -> bool {
        if let Some(expected) = &self.equals {
            return json_equal(expected, observed);
        }
        if let (Some(near), Some(within)) = (&self.near, self.within) {
            return distance(near, observed).is_some_and(|distance| distance <= within);
        }
        let Some(number) = observed.as_f64() else {
            return false;
        };
        self.at_least.is_none_or(|minimum| number >= minimum)
            && self.at_most.is_none_or(|maximum| number <= maximum)
    }

    fn describe_test(&self) -> String {
        if let Some(expected) = &self.equals {
            return format!("to equal {expected}");
        }
        if let (Some(near), Some(within)) = (&self.near, self.within) {
            return format!("within {within} of {near}");
        }
        match (self.at_least, self.at_most) {
            (Some(minimum), Some(maximum)) => format!("from {minimum} to {maximum}"),
            (Some(minimum), None) => format!("at least {minimum}"),
            (None, Some(maximum)) => format!("at most {maximum}"),
            (None, None) => "to be published".to_owned(),
        }
    }

    fn assertion(
        &self,
        default_id: &str,
        passed: bool,
        detail: String,
        observed: Option<Value>,
        tick: Option<u32>,
        named: &Named<'_>,
    ) -> Assertion {
        let id = self.id.clone().unwrap_or_else(|| match tick {
            Some(tick) => format!("{default_id}@{tick}"),
            None => default_id.to_owned(),
        });
        let label = self.label.clone().unwrap_or_else(|| match &self.state {
            Some(key) => format!("{key} {}", self.describe_test()),
            None => format!("{default_id} {}", self.describe_test()),
        });
        Assertion {
            id,
            label,
            passed,
            detail,
            scene: named.scene().map(Path::to_owned),
            object: named.object.map(|(_, label)| label.to_owned()),
            state: self.state.clone(),
            observed,
            tick,
        }
    }
}

fn schema_types(schema: &Value) -> Vec<&str> {
    match schema.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}

fn is_number(schema: &Value) -> bool {
    schema_types(schema)
        .iter()
        .any(|kind| matches!(*kind, "number" | "integer"))
}

fn is_number_array(schema: &Value) -> bool {
    schema_types(schema).contains(&"array") && schema.get("items").is_some_and(is_number)
}

/// JSON equality with numbers compared to a relative tolerance.
pub(crate) fn json_equal(expected: &Value, observed: &Value) -> bool {
    match (expected, observed) {
        (Value::Number(a), Value::Number(b)) => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= NUMBER_TOLERANCE * a.abs().max(b.abs()).max(1.),
            _ => false,
        },
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| json_equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| json_equal(a, b)))
        }
        _ => expected == observed,
    }
}

/// The distance between a number or vector and an observed value of the same shape.
fn distance(target: &Value, observed: &Value) -> Option<f64> {
    match (target, observed) {
        (Value::Number(a), Value::Number(b)) => Some((a.as_f64()? - b.as_f64()?).abs()),
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            let mut sum = 0.;
            for (a, b) in a.iter().zip(b) {
                sum += (a.as_f64()? - b.as_f64()?).powi(2);
            }
            Some(sum.sqrt())
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "scripted_tests.rs"]
mod tests;

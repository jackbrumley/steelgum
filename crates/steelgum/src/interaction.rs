//! Interactions: objects the subject uses with an input action, such as a
//! lever, a door handle or a vehicle seat, and the prompt that names them.
//!
//! An object carries an `interactable`:
//!
//! ```json
//! "interactable": {"action": "INPUT ACTION UUID", "prompt": "Pull lever", "radius": 1.5,
//!                  "cone_degrees": 60, "hold_seconds": 0.5,
//!                  "requires": {"state": "power.on", "equals": true}}
//! ```
//!
//! The nearest interactable whose box is within `radius` of the subject's
//! box, inside its facing cone and whose required state holds is available.
//! Pressing its action uses it, or holding the action for `hold_seconds`
//! does, counted in whole fixed ticks. An object whose `behavior` is `activate` with `"on": "interact"`
//! also activates its target's mover when used (see [`crate::logic`]).
//! [`Interactions`] runs this without Bevy; the runner shows the prompt and
//! sends the typed event.

use std::path::Path;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::declaration::{GameDeclaration, StateKey, valid_state_key};
use crate::input::InputConfig;
use crate::json_schema::{Problem, validate};
use crate::{Scene, SceneObject};

mod runtime;

pub use runtime::{Available, Interacted, Interactions};

/// The available interaction, or null, as runners publish it.
pub const AVAILABLE_STATE: StateKey<Option<Available>> = StateKey::new(
    "interaction.available",
    "The interaction the subject can use now: its object, action and prompt, or null.",
);
/// How far a held interaction has got, as runners publish it.
pub const PROGRESS_STATE: StateKey<Option<f32>> = StateKey::new(
    "interaction.progress",
    "How far a held interaction has got, from 0 to 1, or null when none is held.",
);

/// Characters in a prompt.
pub const MAX_PROMPT_LENGTH: usize = 48;
/// The furthest reach, in metres.
pub const MAX_RADIUS: f32 = 100.;
/// The longest hold, in seconds.
pub const MAX_HOLD_SECONDS: f32 = 60.;

// A scene stores the action's UUID. An edit operation gives the action as
// `InteractableInput`, by label or UUID, and `scene_ops` resolves it. The
// doc comments below are the scene schema's descriptions.

/// An object the subject can use. See the module documentation.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "Interactable")]
pub struct Interactable<Action = crate::identity::Uuid> {
    /// The UUID of the input action that uses it, from the project's
    /// `input` section.
    #[schemars(extend("x-steelgum-ref" = "input_action"))]
    pub action: Action,
    /// What using it does, as the prompt shows it, such as "Pull lever".
    pub prompt: String,
    /// The furthest the subject's box may be from the object's box, in
    /// metres. Zero is touching, so a floor pad's radius is a distance
    /// across the floor whatever the subject's height.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub radius: f32,
    /// The widest angle, in degrees, between the subject's facing and the
    /// direction to the object's centre. Absent: any direction.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::json_text::stored_f32::optional"
    )]
    pub cone_degrees: Option<f32>,
    /// Seconds the action must be held to use it. Absent: a press uses it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::json_text::stored_f32::optional"
    )]
    pub hold_seconds: Option<f32>,
    /// A published state value that must hold for it to be available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<Requirement>,
}

/// An interactable as an edit operation gives it: the action by label or
/// UUID.
pub type InteractableInput = Interactable<String>;

impl<Action> Interactable<Action> {
    /// The same interactable naming its action by `action`.
    pub fn with_action<Other>(self, action: Other) -> Interactable<Other> {
        Interactable {
            action,
            prompt: self.prompt,
            radius: self.radius,
            cone_degrees: self.cone_degrees,
            hold_seconds: self.hold_seconds,
            requires: self.requires,
        }
    }
}

impl InteractableInput {
    /// The JSON Schema of an interactable in an edit operation.
    pub fn input_schema() -> Value {
        crate::json_schema::inline_schema::<Self>()
    }
}

/// A declared state key and the value it must have.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    /// A state key the game declares, such as `power.on`.
    pub state: String,
    /// The value the key must equal. Numbers compare to a small tolerance.
    pub equals: Value,
}

impl Interactable {
    /// The JSON Schema of an interactable, for tool inputs and generated forms.
    pub fn schema() -> Value {
        crate::json_schema::inline_schema::<Self>()
    }

    /// Every rule the values break, at pointers below `at`.
    pub fn problems(&self, at: &str) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut check = |field: &str, ok: bool, message: String| {
            if !ok {
                problems.push(Problem {
                    pointer: format!("{at}/{field}"),
                    message,
                });
            }
        };
        check(
            "prompt",
            !self.prompt.trim().is_empty()
                && self.prompt.chars().count() <= MAX_PROMPT_LENGTH
                && !self.prompt.chars().any(char::is_control),
            format!("needs 1 to {MAX_PROMPT_LENGTH} characters on one line"),
        );
        check(
            "radius",
            self.radius.is_finite() && self.radius > 0. && self.radius <= MAX_RADIUS,
            format!("must be a positive number of metres up to {MAX_RADIUS}"),
        );
        if let Some(cone) = self.cone_degrees {
            check(
                "cone_degrees",
                cone.is_finite() && cone > 0. && cone <= 180.,
                "must be more than 0 and at most 180 degrees".into(),
            );
        }
        if let Some(hold) = self.hold_seconds {
            check(
                "hold_seconds",
                hold.is_finite() && hold > 0. && hold <= MAX_HOLD_SECONDS,
                format!("must be more than 0 and at most {MAX_HOLD_SECONDS} seconds"),
            );
        }
        if let Some(requirement) = &self.requires {
            check(
                "requires/state",
                valid_state_key(&requirement.state),
                "must be a state key: stable IDs joined by dots".into(),
            );
        }
        problems
    }
}

/// Every rule the scene's interactables break on their own, each at a JSON
/// Pointer into the scene file. The scene model calls this when it loads.
pub(crate) fn problems(scene: &Scene) -> Vec<Problem> {
    interactables(scene)
        .flat_map(|(index, _, interactable)| {
            interactable.problems(&format!("/objects/{index}/interactable"))
        })
        .collect()
}

/// Interactables whose action is not one of the input actions.
pub fn check_actions(scene: &Scene, input: &InputConfig) -> Vec<Problem> {
    interactables(scene)
        .filter_map(|(index, object, _)| action_problem(index, object, input))
        .collect()
}

/// The problem with the object at `index` in its scene when its
/// interactable names an action the input section lacks.
pub fn action_problem(index: usize, object: &SceneObject, input: &InputConfig) -> Option<Problem> {
    let interactable = object.interactable.as_ref()?;
    let declared = input
        .actions
        .iter()
        .any(|action| action.uuid == interactable.action);
    (!declared).then(|| Problem {
        pointer: format!("/objects/{index}/interactable/action"),
        message: format!(
            "{} on {:?} is not an input action in the project's input section",
            interactable.action, object.id
        ),
    })
}

/// Check the input actions of the chosen objects' interactables against the
/// project's `input` section. A project without one plays its game's
/// default input, which only the game knows, so its runner checks them
/// when it starts instead.
pub(crate) fn check_project_actions(
    worktree: &Path,
    scene: &Scene,
    chosen: impl Fn(&str) -> bool,
) -> Result<(), crate::scene_edit::SceneEditError> {
    let interactive = scene
        .objects()
        .iter()
        .any(|object| object.interactable.is_some() && chosen(&object.id));
    if !interactive {
        return Ok(());
    }
    let manifest = crate::project::ProjectManifest::discover(worktree).map_err(|error| {
        crate::scene_edit::SceneEditError::Manifest(
            steelgum_platform::error_chain::ErrorChain(&error).to_string(),
        )
    })?;
    let Some(input) = manifest.and_then(|manifest| manifest.input) else {
        return Ok(());
    };
    let problems: Vec<_> = scene
        .objects()
        .iter()
        .enumerate()
        .filter(|(_, object)| chosen(&object.id))
        .filter_map(|(index, object)| action_problem(index, object, &input))
        .collect();
    if problems.is_empty() {
        Ok(())
    } else {
        Err(crate::SceneError::Problems(problems).into())
    }
}

/// Required states that the game does not declare, or values that do not
/// fit the declared schema.
pub fn check_requirements(scene: &Scene, declaration: &GameDeclaration) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (index, object, interactable) in interactables(scene) {
        let Some(requirement) = &interactable.requires else {
            continue;
        };
        let at = format!("/objects/{index}/interactable/requires");
        match declaration.state.get(&requirement.state) {
            None => problems.push(Problem {
                pointer: format!("{at}/state"),
                message: format!(
                    "{:?} on {:?} is not a state key this game declares",
                    requirement.state, object.id
                ),
            }),
            Some(declared) => {
                if let Err(mismatch) = validate(&declared.schema, &requirement.equals) {
                    problems.extend(mismatch.into_iter().map(|problem| Problem {
                        pointer: format!("{at}/equals{}", problem.pointer),
                        message: problem.message,
                    }));
                }
            }
        }
    }
    problems
}

fn interactables(scene: &Scene) -> impl Iterator<Item = (usize, &SceneObject, &Interactable)> {
    scene
        .objects()
        .iter()
        .enumerate()
        .filter_map(|(index, object)| Some((index, object, object.interactable.as_ref()?)))
}

#[cfg(test)]
mod tests;

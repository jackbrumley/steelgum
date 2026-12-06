//! Scene logic: triggers that activate movers, such as a pressure plate that
//! opens a door, a lever that sends a lift up, or a platform that shuttles.
//!
//! A mover is authored on the object that moves, in its `mover` field. A
//! trigger is an object whose `behavior` is `activate`, naming the mover's
//! object as its `target`: it activates while the subject is inside it
//! (`"on": "enter"`) or each time the subject uses its interactable
//! (`"on": "interact"`). `Behavior` in the scene model is the one owner of
//! trigger to target links; [`crate::Behavior::target`] reads them.
//!
//! ```json
//! {"id": "door", "blocks": ["movement", "bodies", "camera", "projectiles"], ...,
//!  "mover": {"kind": "door", "axis": "y", "distance": 1.2, "speed": 4,
//!            "easing": "smooth", "wait": 3}}
//! {"id": "plate", "blocks": [], ...,
//!  "behavior": {"kind": "activate", "target": "door", "on": "enter"}}
//! ```
//!
//! [`Logic`] runs the movers without Bevy, one fixed step at a time, so a
//! game's collision, the renderer and headless tests all read the same
//! positions. It also owns where every object is in play: a game that moves
//! an object itself, such as a driven vehicle, tells it with
//! [`Logic::place`], so the object's triggers, interactable and colliders
//! go with it. It owns which collision layers each object blocks in play
//! too: [`Logic::blocks`] reads them and [`Logic::set_blocks`] changes them,
//! such as for a door the game opens without a mover. Scene version 6
//! added movers, interactables and `activate`.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::declaration::StateKey;
use crate::json_schema::Problem;
use crate::{Behavior, Scene, SceneObject};

mod blocking;
mod placement;
mod runtime;

pub use blocking::BlocksError;
pub use placement::{PlaceError, Pose};
pub use runtime::{Logic, LogicError, LogicEvent, MoverPhase};

/// Every mover's phase by object ID, as runners publish it.
pub const MOVERS_STATE: StateKey<BTreeMap<String, MoverPhase>> = StateKey::new(
    "logic.movers",
    "Each mover's phase by object ID: closed, opening, open or closing.",
);
/// The enter triggers the subject stands in, as runners publish them.
pub const TRIGGERS_STATE: StateKey<Vec<String>> = StateKey::new(
    "logic.triggers",
    "The IDs of the enter triggers the subject is inside, sorted.",
);

/// The furthest a mover travels, in metres.
pub const MAX_DISTANCE: f32 = 1000.;
/// The fastest a mover travels, in metres per second.
pub const MAX_SPEED: f32 = 1000.;
/// The longest a mover waits, in seconds.
pub const MAX_WAIT: f32 = 3600.;

/// How an object moves when its triggers activate it.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Mover {
    /// How the mover answers its triggers.
    pub kind: MoverKind,
    /// The object's own axis it travels along, after its rotation.
    pub axis: Axis,
    /// Metres from rest to the far end. A negative distance travels the
    /// other way along the axis.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub distance: f32,
    /// Metres per second.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub speed: f32,
    /// How the mover speeds up and slows down between its ends.
    pub easing: Easing,
    /// Seconds. A door closes this long after its last trigger releases
    /// it, and stays open without it. A lift returns to rest this long
    /// after reaching its far end, and stays there without it. A slider
    /// pauses this long at each end.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::json_text::stored_f32::optional"
    )]
    pub wait: Option<f32>,
}

/// What activation does to a mover.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoverKind {
    /// Opens while a trigger holds it or after an interaction, then closes
    /// after `wait`. It never closes on the subject standing in its way.
    Door,
    /// Each activation sends it to the other end.
    Lift,
    /// Shuttles between its ends while activated, and always when no
    /// trigger targets it. It returns to rest when released.
    Slider,
}

/// An axis of the object's own frame.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }
}

/// The shape of a mover's travel between its ends.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Easing {
    /// Constant speed.
    Linear,
    /// Eases in and out with a smoothstep curve.
    Smooth,
}

impl Easing {
    /// The fraction of the distance covered at a fraction of the travel time.
    pub fn apply(self, progress: f32) -> f32 {
        let progress = progress.clamp(0., 1.);
        match self {
            Self::Linear => progress,
            Self::Smooth => progress * progress * (3. - 2. * progress),
        }
    }
}

/// When a trigger activates its target.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Activation {
    /// While the subject is inside this pass-through object.
    Enter,
    /// Each time the subject uses this object's interactable.
    Interact,
}

impl Mover {
    /// The JSON Schema of a mover, for tool inputs and generated forms.
    pub fn schema() -> serde_json::Value {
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
            "distance",
            self.distance.is_finite() && self.distance != 0. && self.distance.abs() <= MAX_DISTANCE,
            format!("must be a non-zero number of metres up to {MAX_DISTANCE} either way"),
        );
        check(
            "speed",
            self.speed.is_finite() && self.speed > 0. && self.speed <= MAX_SPEED,
            format!("must be a positive number of metres per second up to {MAX_SPEED}"),
        );
        if let Some(wait) = self.wait {
            check(
                "wait",
                wait.is_finite() && (0. ..=MAX_WAIT).contains(&wait),
                format!("must be from 0 to {MAX_WAIT} seconds"),
            );
        }
        problems
    }
}

/// Every rule a scene's movers and triggers break, each at a JSON Pointer
/// into the scene file. The scene model calls this when a scene loads.
pub(crate) fn problems(scene: &Scene) -> Vec<Problem> {
    let mut problems = Vec::new();
    for (index, object) in scene.objects().iter().enumerate() {
        let at = format!("/objects/{index}");
        if let Some(mover) = &object.mover {
            problems.extend(mover.problems(&format!("{at}/mover")));
            if in_structure(scene, &object.id) {
                problems.push(Problem {
                    pointer: format!("{at}/mover"),
                    message: format!(
                        "{:?} is a destructible structure piece, which moves only by physics",
                        object.id
                    ),
                });
            }
        }
        if let Some(Behavior::Activate { target, on }) = &object.behavior {
            problems.extend(activation_problems(scene, object, *target, *on, &at));
        }
    }
    problems
}

fn activation_problems(
    scene: &Scene,
    trigger: &SceneObject,
    target: crate::identity::Uuid,
    on: Activation,
    at: &str,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut problem = |field: &str, message: String| {
        problems.push(Problem {
            pointer: format!("{at}/{field}"),
            message,
        });
    };
    match scene.object_by_uuid(target) {
        _ if target == trigger.uuid => {
            problem("behavior/target", "must name another object".into());
        }
        None => problem(
            "behavior/target",
            format!("{target} is not the UUID of an object in this scene"),
        ),
        Some(object) if object.mover.is_none() => problem(
            "behavior/target",
            format!("{:?} has no mover to activate", object.id),
        ),
        Some(_) => {}
    }
    match on {
        Activation::Enter if trigger.blocks.contains(crate::CollisionLayer::Movement) => problem(
            "blocks",
            "a trigger the subject enters must not block movement".into(),
        ),
        Activation::Interact if trigger.interactable.is_none() => problem(
            "behavior/on",
            "an interact trigger needs an interactable on the same object".into(),
        ),
        Activation::Enter | Activation::Interact => {}
    }
    problems
}

/// Whether the object is a piece of a destructible structure group.
pub(crate) fn in_structure(scene: &Scene, id: &str) -> bool {
    scene
        .group_of(id)
        .is_some_and(|group| group.structure.is_some())
}

#[cfg(test)]
mod tests;

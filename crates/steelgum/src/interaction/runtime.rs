//! Finding the available interaction and using it, one fixed step at a time.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

use super::Interactable;
use crate::logic::Logic;
use crate::playtest::scripted::json_equal;
use crate::subject::Subject;
use crate::{Scene, SceneObject};

/// The interaction the subject can use now, as games publish it.
#[derive(Clone, Debug, JsonSchema, PartialEq, Serialize)]
pub struct Available {
    /// The object's stable ID.
    pub object: String,
    /// The input action that uses it.
    pub action: String,
    /// What using it does, such as "Pull lever".
    pub prompt: String,
    /// The action must be held for this many seconds; absent for a press.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hold_seconds: Option<f32>,
}

/// The subject used an interactable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interacted {
    pub object: String,
    pub action: String,
}

/// Using an interactable: a press, or a hold in progress.
#[derive(Clone, Debug, PartialEq)]
enum Use {
    Ready,
    /// The action has been held on `object` for `seconds`.
    Holding {
        object: String,
        seconds: f32,
    },
}

/// A scene's interactables in play. See the module documentation.
#[derive(Clone, Debug)]
pub struct Interactions {
    objects: Vec<SceneObject>,
    available: Option<Available>,
    state: Use,
    /// Actions that were pressed last step, so only a new press starts a use.
    pressed_before: BTreeSet<String>,
}

impl Interactions {
    pub fn new(scene: &Scene) -> Self {
        Self {
            objects: scene
                .objects()
                .iter()
                .filter(|object| object.interactable.is_some())
                .cloned()
                .collect(),
            available: None,
            state: Use::Ready,
            pressed_before: BTreeSet::new(),
        }
    }

    /// The interaction available after the last step.
    pub fn available(&self) -> Option<&Available> {
        self.available.as_ref()
    }

    /// How far a hold has got, from 0 to 1, while one is in progress.
    pub fn progress(&self) -> Option<f32> {
        let Use::Holding { seconds, .. } = &self.state else {
            return None;
        };
        let hold = self.available.as_ref()?.hold_seconds?;
        Some((seconds / hold).min(1.))
    }

    /// Advance `seconds`. `pressed` tells whether an input action is held
    /// now; `state` reads a published state value for `requires`. Objects
    /// are measured where `logic` has them now: moved by a mover or placed
    /// by the game.
    pub fn step(
        &mut self,
        seconds: f32,
        subject: Option<&Subject>,
        logic: &Logic,
        pressed: impl Fn(&str) -> bool,
        state: impl Fn(&str) -> Option<Value>,
    ) -> Option<Interacted> {
        self.available = subject.and_then(|subject| self.nearest(subject, logic, &state));
        let actions: BTreeSet<String> = self
            .objects
            .iter()
            .filter_map(|object| object.interactable.as_ref())
            .map(|interactable| interactable.action.clone())
            .filter(|action| pressed(action))
            .collect();
        let used = self.advance(seconds, &actions);
        self.pressed_before = actions;
        used
    }

    /// Move the use along with the pressed actions, firing when it completes.
    fn advance(&mut self, seconds: f32, pressed: &BTreeSet<String>) -> Option<Interacted> {
        let Some(available) = &self.available else {
            self.state = Use::Ready;
            return None;
        };
        let held = pressed.contains(&available.action);
        let held_for = match &self.state {
            Use::Ready if held && !self.pressed_before.contains(&available.action) => seconds,
            Use::Holding {
                object,
                seconds: before,
            } if held && object == &available.object => before + seconds,
            Use::Ready | Use::Holding { .. } => {
                self.state = Use::Ready;
                return None;
            }
        };
        let complete = available.hold_seconds.is_none_or(|hold| held_for >= hold);
        if complete {
            self.state = Use::Ready;
            return Some(Interacted {
                object: available.object.clone(),
                action: available.action.clone(),
            });
        }
        self.state = Use::Holding {
            object: available.object.clone(),
            seconds: held_for,
        };
        None
    }

    /// The nearest interactable in reach and in view whose requirement holds.
    /// Equal distances go to the lower ID, so the choice never flickers.
    fn nearest(
        &self,
        subject: &Subject,
        logic: &Logic,
        state: &impl Fn(&str) -> Option<Value>,
    ) -> Option<Available> {
        self.objects
            .iter()
            .filter_map(|object| {
                let interactable = object.interactable.as_ref()?;
                let pose = logic.pose(object);
                let distance = subject.distance_to(object, pose);
                let usable = distance <= interactable.radius
                    && faces(subject, interactable, pose.center, distance)
                    && requirement_holds(interactable, state);
                usable.then_some((distance, object, interactable))
            })
            .min_by(|(a, first, _), (b, second, _)| {
                a.total_cmp(b).then_with(|| first.id.cmp(&second.id))
            })
            .map(|(_, object, interactable)| Available {
                object: object.id.clone(),
                action: interactable.action.clone(),
                prompt: interactable.prompt.clone(),
                hold_seconds: interactable.hold_seconds,
            })
    }
}

/// Whether the subject faces the object closely enough. A subject whose
/// box touches the object's box always does.
fn faces(subject: &Subject, interactable: &Interactable, center: [f32; 3], distance: f32) -> bool {
    let Some(cone) = interactable.cone_degrees else {
        return true;
    };
    if distance == 0. {
        return true;
    }
    subject.angle_to(center).is_some_and(|angle| angle <= cone)
}

fn requirement_holds(interactable: &Interactable, state: &impl Fn(&str) -> Option<Value>) -> bool {
    let Some(requirement) = &interactable.requires else {
        return true;
    };
    state(&requirement.state).is_some_and(|value| json_equal(&requirement.equals, &value))
}

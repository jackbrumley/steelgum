//! Running a scene's triggers and movers, one fixed step at a time.

use crate::identity::Uuid;
use std::collections::BTreeMap;

use glam::Vec3;
use schemars::JsonSchema;
use serde::Serialize;

use super::blocking::{Blocking, BlocksError};
use super::placement::{self, PlaceError, Placeable, Pose};
use super::{Activation, Easing, MoverKind, in_structure};
use crate::subject::Subject;
use crate::{Behavior, CollisionLayers, Scene, SceneObject};

/// Where a mover is between its ends.
#[derive(Clone, Copy, Debug, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoverPhase {
    /// At rest, where the scene places it.
    Closed,
    Opening,
    /// At its far end.
    Open,
    Closing,
}

/// Something scene logic did in a step, for scene events and playtests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LogicEvent {
    /// The subject entered a trigger or used an interact trigger.
    TriggerActivated { trigger: String, target: String },
    /// A mover reached its far end.
    MoverOpened { mover: String },
    /// A mover came back to rest.
    MoverClosed { mover: String },
}

/// A scene's movers and triggers in play, and the one owner of where
/// objects are in play. See the module documentation.
#[derive(Clone, Debug)]
pub struct Logic {
    movers: Vec<MoverState>,
    triggers: Vec<TriggerState>,
    /// Every object without a mover, by ID, and whether the game may place it.
    placeable: BTreeMap<String, Placeable>,
    /// Where the game put the objects it moves itself.
    placed: BTreeMap<String, Pose>,
    /// The collision layers objects block in play.
    blocking: Blocking,
}

#[derive(Clone, Debug)]
struct MoverState {
    object: SceneObject,
    /// The world-space vector from rest to the far end.
    travel: Vec3,
    kind: MoverKind,
    easing: Easing,
    /// Progress per second; infinite for an instant move.
    rate: f32,
    wait: Option<f32>,
    /// Whether any trigger targets it. A slider without one always runs.
    targeted: bool,
    phase: MoverPhase,
    /// From 0 at rest to 1 at the far end, in travel time.
    progress: f32,
    /// Seconds spent at the current end, or since a door's release.
    timer: f32,
    /// A slider's interact triggers switch it on and off.
    switched_on: bool,
}

#[derive(Clone, Debug)]
struct TriggerState {
    object: SceneObject,
    mover: usize,
    on: Activation,
    /// An `open_door_on_enter` trigger fires only once.
    once: bool,
    occupied: bool,
    fired: bool,
}

/// What a mover's triggers did this step.
#[derive(Clone, Copy, Debug, Default)]
struct Activity {
    /// An enter trigger holds it.
    held: bool,
    /// Triggers that started this step: entered, or used.
    starts: u32,
    /// Of those, interactions.
    interactions: u32,
}

/// Why a scene's logic cannot run.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("trigger {trigger:?} targets {target:?}, which has no mover")]
pub struct LogicError {
    pub trigger: String,
    pub target: String,
}

impl Logic {
    /// The scene's movers at rest and its triggers unoccupied.
    pub fn new(scene: &Scene) -> Result<Self, LogicError> {
        let mut movers: Vec<MoverState> = scene
            .objects()
            .iter()
            .filter_map(|object| {
                let mover = object.mover.as_ref()?;
                let local = mover.axis.index();
                let matrix = object.rotation_matrix();
                let axis = Vec3::new(matrix[0][local], matrix[1][local], matrix[2][local]);
                Some(MoverState::new(
                    object,
                    axis * mover.distance,
                    mover.kind,
                    mover.easing,
                    mover.speed / mover.distance.abs(),
                    mover.wait,
                ))
            })
            .collect();
        let mut triggers = Vec::new();
        for object in scene.objects() {
            let (target, on, once) = match &object.behavior {
                Some(Behavior::Activate { target, on }) => (*target, *on, false),
                Some(Behavior::OpenDoorOnEnter { target, lift }) => {
                    lifted_door(scene, &mut movers, object, *target, *lift)?;
                    (*target, Activation::Enter, true)
                }
                Some(Behavior::EnterScene { .. }) | None => continue,
            };
            let mover = movers
                .iter()
                .position(|mover| mover.object.uuid == target)
                .ok_or_else(|| LogicError {
                    trigger: object.id.clone(),
                    target: scene
                        .label_of(target)
                        .map_or_else(|| target.to_string(), str::to_owned),
                })?;
            movers[mover].targeted = true;
            triggers.push(TriggerState {
                object: object.clone(),
                mover,
                on,
                once,
                occupied: false,
                fired: false,
            });
        }
        let placeable = scene
            .objects()
            .iter()
            .filter(|object| !movers.iter().any(|mover| mover.object.id == object.id))
            .map(|object| {
                let placeable = if in_structure(scene, &object.id) {
                    Placeable::StructurePiece
                } else {
                    Placeable::Yes
                };
                (object.id.clone(), placeable)
            })
            .collect();
        Ok(Self {
            movers,
            triggers,
            placeable,
            placed: BTreeMap::new(),
            blocking: Blocking::new(scene),
        })
    }

    /// Put an object the game moves itself, such as a driven vehicle, at
    /// `pose`. Its triggers, interactable and colliders follow it from the
    /// next step. Movers move only by scene logic and destructible
    /// structure pieces only by physics, so neither can be placed.
    pub fn place(&mut self, id: &str, pose: Pose) -> Result<(), PlaceError> {
        let has_mover = self.movers.iter().any(|mover| mover.object.id == id);
        placement::check(id, &pose, self.placeable.get(id).copied(), has_mover)?;
        self.placed.insert(id.to_owned(), pose);
        Ok(())
    }

    /// Advance `seconds`. `subject` is the body triggers test, if the game
    /// has one; `interacted` names the interactables used this step.
    pub fn step(
        &mut self,
        seconds: f32,
        subject: Option<&Subject>,
        interacted: &[String],
    ) -> Vec<LogicEvent> {
        let mut events = Vec::new();
        let mut activity = vec![Activity::default(); self.movers.len()];
        for index in 0..self.triggers.len() {
            let pose = self.pose(&self.triggers[index].object);
            let trigger = &mut self.triggers[index];
            let started = match trigger.on {
                Activation::Enter => {
                    let inside =
                        subject.is_some_and(|subject| subject.overlaps(&trigger.object, pose));
                    let entered = inside && !trigger.occupied && !(trigger.once && trigger.fired);
                    trigger.occupied = inside;
                    activity[trigger.mover].held |= inside && !trigger.once;
                    entered
                }
                Activation::Interact => {
                    let used = interacted.contains(&trigger.object.id);
                    activity[trigger.mover].interactions += u32::from(used);
                    used
                }
            };
            if started {
                trigger.fired = true;
                activity[trigger.mover].starts += 1;
                events.push(LogicEvent::TriggerActivated {
                    trigger: trigger.object.id.clone(),
                    target: self.movers[trigger.mover].object.id.clone(),
                });
            }
        }
        for (mover, activity) in self.movers.iter_mut().zip(activity) {
            let blocked = subject.is_some_and(|subject| mover.in_the_way(subject));
            mover.decide(activity, blocked);
            events.extend(mover.advance(seconds));
        }
        events
    }

    /// Where an object is now: where the game placed it, where its mover
    /// has taken it, or where the scene places it.
    pub fn pose(&self, object: &SceneObject) -> Pose {
        if let Some(pose) = self.placed.get(&object.id) {
            return *pose;
        }
        Pose {
            center: self.center(&object.id).unwrap_or(object.center),
            rotation: object.rotation,
        }
    }

    /// An object's centre now. See [`Self::pose`].
    pub fn position(&self, object: &SceneObject) -> [f32; 3] {
        self.pose(object).center
    }

    /// A mover's current centre, or `None` for an object without one.
    pub fn center(&self, id: &str) -> Option<[f32; 3]> {
        self.movers
            .iter()
            .find(|mover| mover.object.id == id)
            .map(MoverState::center)
    }

    /// Every mover's ID and current centre, in scene order.
    pub fn centers(&self) -> impl Iterator<Item = (&str, [f32; 3])> {
        self.movers
            .iter()
            .map(|mover| (mover.object.id.as_str(), mover.center()))
    }

    /// Every object that is not where the scene places it: each mover, in
    /// scene order, then each object the game placed, by ID.
    pub fn poses(&self) -> impl Iterator<Item = (&str, Pose)> {
        let movers = self.movers.iter().map(|mover| {
            let pose = Pose {
                center: mover.center(),
                rotation: mover.object.rotation,
            };
            (mover.object.id.as_str(), pose)
        });
        movers.chain(self.placed.iter().map(|(id, pose)| (id.as_str(), *pose)))
    }

    /// The collision layers an object blocks now: the ones the game set
    /// with [`Self::set_blocks`], or its authored `blocks`.
    pub fn blocks(&self, object: &SceneObject) -> CollisionLayers {
        self.blocking.get(&object.id, object.blocks)
    }

    /// Change the collision layers an object blocks in play, such as a
    /// door the game opened without a mover, which stops blocking
    /// movement. Games, colliders through `SceneColliders::follow` and
    /// camera probes see the change at once. A structure piece must keep
    /// blocking movement.
    pub fn set_blocks(&mut self, id: &str, layers: CollisionLayers) -> Result<(), BlocksError> {
        self.blocking.set(id, layers)
    }

    /// Every object whose layers the game changed, by ID, with the layers
    /// it blocks now.
    pub fn changed_blocks(&self) -> impl Iterator<Item = (&str, CollisionLayers)> {
        self.blocking.changed()
    }

    /// Every mover's phase, by object ID.
    pub fn phases(&self) -> BTreeMap<String, MoverPhase> {
        self.movers
            .iter()
            .map(|mover| (mover.object.id.clone(), mover.phase))
            .collect()
    }

    /// The enter triggers the subject is inside, sorted by ID.
    pub fn occupied_triggers(&self) -> Vec<String> {
        let mut occupied: Vec<String> = self
            .triggers
            .iter()
            .filter(|trigger| trigger.occupied)
            .map(|trigger| trigger.object.id.clone())
            .collect();
        occupied.sort();
        occupied
    }
}

/// An `open_door_on_enter` trigger lifts its target straight up at once and keeps
/// it there. It becomes an instant door mover, unless an earlier trigger
/// already made one for the same target.
fn lifted_door(
    scene: &Scene,
    movers: &mut Vec<MoverState>,
    trigger: &SceneObject,
    target: Uuid,
    lift: f32,
) -> Result<(), LogicError> {
    if movers.iter().any(|mover| mover.object.uuid == target) {
        return Ok(());
    }
    let door = scene.object_by_uuid(target).ok_or_else(|| LogicError {
        trigger: trigger.id.clone(),
        target: target.to_string(),
    })?;
    movers.push(MoverState::new(
        door,
        Vec3::Y * lift,
        MoverKind::Door,
        Easing::Linear,
        f32::INFINITY,
        None,
    ));
    Ok(())
}

impl MoverState {
    fn new(
        object: &SceneObject,
        travel: Vec3,
        kind: MoverKind,
        easing: Easing,
        rate: f32,
        wait: Option<f32>,
    ) -> Self {
        Self {
            object: object.clone(),
            travel,
            kind,
            easing,
            rate,
            wait,
            targeted: false,
            phase: MoverPhase::Closed,
            progress: 0.,
            timer: 0.,
            switched_on: false,
        }
    }

    fn center(&self) -> [f32; 3] {
        (Vec3::from_array(self.object.center) + self.travel * self.easing.apply(self.progress))
            .to_array()
    }

    /// The subject stands where the mover would come to rest.
    fn in_the_way(&self, subject: &Subject) -> bool {
        subject.overlaps(&self.object, Pose::authored(&self.object))
    }

    fn waited(&self) -> bool {
        self.wait.is_some_and(|wait| self.timer >= wait)
    }

    /// Choose the direction of travel from this step's activity.
    fn decide(&mut self, activity: Activity, blocked: bool) {
        use MoverPhase::{Closed, Closing, Open, Opening};
        match self.kind {
            MoverKind::Door => {
                if activity.held || activity.starts > 0 {
                    self.timer = 0.;
                    if matches!(self.phase, Closed | Closing) {
                        self.phase = Opening;
                    }
                } else if self.phase == Open && self.waited() && !blocked {
                    self.phase = Closing;
                }
                if self.phase == Closing && blocked {
                    self.phase = Opening;
                }
            }
            MoverKind::Lift => {
                for _ in 0..activity.starts {
                    self.phase = match self.phase {
                        Closed | Closing => Opening,
                        Open | Opening => Closing,
                    };
                }
                if self.phase == Open && self.waited() {
                    self.phase = Closing;
                }
            }
            MoverKind::Slider => {
                if activity.interactions % 2 == 1 {
                    self.switched_on = !self.switched_on;
                }
                let running = !self.targeted || activity.held || self.switched_on;
                self.phase = match self.phase {
                    Closed if running && self.wait.is_none_or(|wait| self.timer >= wait) => Opening,
                    Open if !running || self.wait.is_none_or(|wait| self.timer >= wait) => Closing,
                    Opening if !running => Closing,
                    phase => phase,
                };
            }
        }
    }

    /// Move along the chosen direction, reporting an arrival at either end.
    fn advance(&mut self, seconds: f32) -> Option<LogicEvent> {
        let travelled = if self.rate.is_finite() {
            self.rate * seconds
        } else {
            1.
        };
        match self.phase {
            MoverPhase::Opening => {
                self.progress += travelled;
                (self.progress >= 1.).then(|| {
                    self.progress = 1.;
                    self.phase = MoverPhase::Open;
                    self.timer = 0.;
                    LogicEvent::MoverOpened {
                        mover: self.object.id.clone(),
                    }
                })
            }
            MoverPhase::Closing => {
                self.progress -= travelled;
                (self.progress <= 0.).then(|| {
                    self.progress = 0.;
                    self.phase = MoverPhase::Closed;
                    self.timer = 0.;
                    LogicEvent::MoverClosed {
                        mover: self.object.id.clone(),
                    }
                })
            }
            MoverPhase::Open | MoverPhase::Closed => {
                self.timer += seconds;
                None
            }
        }
    }
}

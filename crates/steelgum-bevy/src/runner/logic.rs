//! Scene logic and interactions in a running game: the runner steps the
//! scene's triggers, movers and interactables each fixed tick, so a game
//! gets doors, lifts and interaction prompts from its scene data alone.
//!
//! The game marks the entity the logic follows with [`Subject`]: its player,
//! or its camera when it has no player. Each fixed tick, in
//! `FixedPostUpdate` after the game's own `FixedUpdate` rules, the runner
//! finds the available interaction, uses it when its input action is
//! pressed, sends [`Interacted`], steps [`steelgum::logic::Logic`] and
//! reports what happened as scene events. Before that it places the
//! objects the game moves itself, marked with [`GamePlaced`]. The meshes of
//! movers and placed objects follow in `PostUpdate`. Games that collide
//! with the scene read [`SceneLogic::position`]; games on
//! `steelgum-physics` call `SceneColliders::follow` with
//! [`SceneLogic::logic`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use steelgum::interaction::{
    AVAILABLE_STATE, Available, Interactions, PROGRESS_STATE, check_actions, check_requirements,
};
use steelgum::logic::{Logic, LogicEvent, MOVERS_STATE, PlaceError, Pose, TRIGGERS_STATE};
use steelgum::subject::Subject as Body;
use steelgum::{Scene, SceneError, SceneObject};
use steelgum_platform::error_chain::ErrorChain;

use super::events::GameEvents;
use super::placement::{GamePlaced, place_game_objects};
use super::state::{GameState, RunnerApp};
use crate::input::InputActions;
use crate::live_reload::{LiveReloadApp, SceneReloaded};
use crate::scene::{SceneMesh, authored_rotation};

/// Marks the entity scene logic follows: the game's player, or its camera.
/// Its `Transform` gives the position and, looking along its forward axis,
/// the facing. A game keeps exactly one.
#[derive(Component, Clone, Copy, Debug)]
pub struct Subject {
    /// Half the body's width, height and depth, in metres, for triggers
    /// and for doors that must not close on it.
    pub half_extents: Vec3,
}

/// The subject used an interactable: read it with a `MessageReader` in
/// the game's rules, which run on the next tick.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Interacted {
    /// The interactable object's stable ID.
    pub object: String,
    /// The UUID of the input action that used it.
    pub action: steelgum::Uuid,
}

/// The running scene's movers, triggers and interactables.
#[derive(Resource)]
pub struct SceneLogic {
    scene: Arc<Scene>,
    /// The project-relative scene file, for scene events and live reload.
    path: Option<PathBuf>,
    logic: Logic,
    interactions: Interactions,
    /// The logic at rest, for a restart.
    start: (Logic, Interactions),
}

impl SceneLogic {
    /// Logic for a scene. `path` is project-relative, or `None` for a scene
    /// outside the project, whose events have no file to name.
    pub fn new(scene: Arc<Scene>, path: Option<PathBuf>) -> Result<Self, String> {
        let logic = Logic::new(&scene).map_err(|error| ErrorChain(&error).to_string())?;
        let interactions = Interactions::new(&scene);
        Ok(Self {
            scene,
            path,
            start: (logic.clone(), interactions.clone()),
            logic,
            interactions,
        })
    }

    /// Put every mover back at rest, every placed object back where the
    /// scene places it and clear the triggers, as when the game restarts
    /// its level.
    pub fn restart(&mut self) {
        let (logic, interactions) = &self.start;
        self.logic.clone_from(logic);
        self.interactions.clone_from(interactions);
    }

    pub fn logic(&self) -> &Logic {
        &self.logic
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The scene, shared, so a reload shows as a different one.
    #[cfg(feature = "character")]
    pub(crate) fn shared_scene(&self) -> &Arc<Scene> {
        &self.scene
    }

    /// Where an object is now, with its mover's travel.
    pub fn position(&self, object: &SceneObject) -> [f32; 3] {
        self.logic.position(object)
    }

    /// Where an object is now and how it is turned. See [`Logic::pose`].
    pub fn pose(&self, object: &SceneObject) -> Pose {
        self.logic.pose(object)
    }

    /// Put an object the game moves itself where the game has it. A game
    /// with an entity for the object marks it with [`GamePlaced`] instead,
    /// and the runner calls this each fixed tick. See [`Logic::place`].
    pub fn place(&mut self, id: &str, pose: Pose) -> Result<(), PlaceError> {
        self.logic.place(id, pose)
    }

    /// The interaction the subject can use now.
    pub fn available(&self) -> Option<&Available> {
        self.interactions.available()
    }

    /// How far a held interaction has got, from 0 to 1.
    pub fn progress(&self) -> Option<f32> {
        self.interactions.progress()
    }

    /// Rules that need the game: interactable actions against the input
    /// in effect, and required states against the declaration.
    pub(crate) fn check(
        &self,
        input: Option<&InputActions>,
        state: &GameState,
    ) -> Result<(), String> {
        let mut problems = check_requirements(&self.scene, state.declaration());
        match input {
            Some(input) => problems.extend(check_actions(&self.scene, input.map().authored())),
            None if self
                .scene
                .objects()
                .iter()
                .any(|object| object.interactable.is_some()) =>
            {
                return Err(
                    "The scene has interactables, but the project and the game declare no input actions"
                        .into(),
                );
            }
            None => {}
        }
        if problems.is_empty() {
            return Ok(());
        }
        let scene = self
            .path
            .as_ref()
            .map_or_else(|| "The scene".to_owned(), |path| path.display().to_string());
        Err(format!("{scene}: {}", SceneError::Problems(problems)))
    }
}

/// Add scene logic to the app. The runner calls this before the game's
/// plugin, which may replace [`SceneLogic`] for a scene of its own.
pub(crate) fn plugin(app: &mut App, logic: Option<SceneLogic>) {
    if let Some(logic) = logic {
        app.insert_resource(logic);
    }
    app.add_message::<Interacted>()
        .add_systems(
            FixedPostUpdate,
            (place_game_objects, step)
                .chain()
                .run_if(resource_exists::<SceneLogic>),
        )
        .add_systems(
            PostUpdate,
            place_meshes
                .run_if(resource_exists::<SceneLogic>)
                .before(bevy::transform::TransformSystems::Propagate),
        )
        .publish_state(publish.run_if(resource_exists::<SceneLogic>))
        .on_scene_reload(reload.run_if(resource_exists::<SceneLogic>));
}

/// The subject's body, if the game marked exactly one entity.
fn body(subjects: &Query<(&Subject, &Transform)>, warned: &mut bool) -> Option<Body> {
    let mut found = subjects.iter();
    let (subject, transform) = found.next()?;
    if found.next().is_some() {
        if !*warned {
            steelgum_platform::log::error(
                "Steelgum runner: more than one entity is a Subject, so scene logic follows none",
            );
            *warned = true;
        }
        return None;
    }
    Some(Body {
        center: transform.translation.to_array(),
        half_extents: subject.half_extents.to_array(),
        facing: transform.forward().as_vec3().to_array(),
    })
}

/// What the logic reads besides the subject: pressed actions and published state.
#[derive(SystemParam)]
struct Readings<'w> {
    input: Option<Res<'w, InputActions>>,
    state: Res<'w, GameState>,
}

/// Where the logic reports what happened.
#[derive(SystemParam)]
struct Reports<'w> {
    events: ResMut<'w, GameEvents>,
    interacted: MessageWriter<'w, Interacted>,
}

fn step(
    time: Res<Time<Fixed>>,
    mut scene_logic: ResMut<SceneLogic>,
    subjects: Query<(&Subject, &Transform)>,
    readings: Readings,
    reports: Reports,
    mut warned: Local<bool>,
) {
    let tick = time.timestep();
    let body = body(&subjects, &mut warned);
    let Readings { input, state } = readings;
    let Reports {
        mut events,
        mut interacted,
    } = reports;
    let scene_logic = &mut *scene_logic;
    let pressed = |uuid: steelgum::Uuid| {
        input.as_ref().is_some_and(|input| {
            input
                .map()
                .action_by_uuid(uuid)
                .is_ok_and(|action| input.pressed(action))
        })
    };
    let used =
        scene_logic
            .interactions
            .step(tick, body.as_ref(), &scene_logic.logic, pressed, |key| {
                state.get(key).cloned()
            });
    let used_ids: Vec<String> = used.iter().map(|used| used.object.clone()).collect();
    let happened = scene_logic
        .logic
        .step(tick.as_secs_f32(), body.as_ref(), &used_ids);
    if let Some(used) = used {
        let prompt = scene_logic
            .scene
            .object(&used.object)
            .and_then(|object| object.interactable.as_ref())
            .map_or_else(
                || used.object.clone(),
                |interactable| interactable.prompt.clone(),
            );
        report(
            scene_logic,
            &mut events,
            "interacted",
            &prompt,
            &used.object,
        );
        interacted.write(Interacted {
            object: used.object,
            action: used.action,
        });
    }
    for event in happened {
        let (kind, label, object) = match &event {
            LogicEvent::TriggerActivated { trigger, .. } => {
                ("trigger-activated", "Trigger activated", trigger)
            }
            LogicEvent::MoverOpened { mover } => ("mover-opened", "Mover opened", mover),
            LogicEvent::MoverClosed { mover } => ("mover-closed", "Mover closed", mover),
        };
        report(scene_logic, &mut events, kind, label, object);
    }
}

/// Report a scene event at an object, where it is now.
fn report(logic: &SceneLogic, events: &mut GameEvents, kind: &str, label: &str, object: &str) {
    let Some(path) = &logic.path else {
        // A scene outside the project has no file for the timeline to name.
        return;
    };
    let position = logic
        .scene
        .object(object)
        .map(|object| logic.position(object));
    if let Err(message) = events.scene_event(path, kind, label, Some(object), position) {
        steelgum_platform::log::error(format_args!("Steelgum runner: {message}"));
    }
}

/// Draw the mesh of each mover and placed object where the logic has it.
/// A mesh the game marked as placed is already where the game put it.
fn place_meshes(
    logic: Res<SceneLogic>,
    mut meshes: Query<(&SceneMesh, &mut Transform), Without<GamePlaced>>,
) {
    let poses: BTreeMap<&str, Pose> = logic.logic.poses().collect();
    for (mesh, mut transform) in &mut meshes {
        let Some(pose) = poses.get(mesh.id.as_str()) else {
            continue;
        };
        let center = Vec3::from_array(pose.center);
        if transform.translation != center {
            transform.translation = center;
        }
        let rotation = authored_rotation(pose.rotation);
        if transform.rotation != rotation {
            transform.rotation = rotation;
        }
    }
}

fn publish(logic: Res<SceneLogic>, mut state: ResMut<GameState>) {
    state.set(MOVERS_STATE, &logic.logic.phases());
    state.set(TRIGGERS_STATE, &logic.logic.occupied_triggers());
    state.set(AVAILABLE_STATE, &logic.interactions.available().cloned());
    state.set(PROGRESS_STATE, &logic.interactions.progress());
}

/// An edited scene starts its logic again from rest.
fn reload(mut reloaded: MessageReader<SceneReloaded>, mut logic: ResMut<SceneLogic>) {
    for message in reloaded.read() {
        if logic.path.as_deref() != Some(message.path.as_path()) {
            continue;
        }
        match SceneLogic::new(Arc::clone(&message.scene), logic.path.clone()) {
            Ok(fresh) => *logic = fresh,
            Err(problem) => steelgum_platform::log::error(format_args!(
                "Steelgum runner: kept the scene logic of {}: {problem}",
                message.path.display()
            )),
        }
    }
}

//! The runner's character controller: a game marks its player entity with
//! [`Character`] and the runner moves it.
//!
//! Each fixed tick, in [`CharacterSystems`], the runner builds the
//! character's intent from the profile's input actions (presses latched
//! from every frame since the last tick), the scripted look turn and, in
//! play with the cursor grabbed, mouse motion; moves the scene colliders
//! with the scene logic; and steps a `steelgum::character::CharacterMotor`
//! through them. The entity's `Transform` follows: its translation is the
//! body's centre and its rotation the facing. The runner makes the
//! character the scene logic's `Subject`, carries it on the lift or
//! platform it stands on, places it for capture shots, publishes its
//! state and reloads its profile live. Games read [`CharacterMotion`] for
//! the eye, stance, pitch and ground point, and run rules that depend on
//! where the character is after [`CharacterSystems`].
//!
//! The profile's `controls.tier_locks` lock tiers while their actions are
//! held, its drains run while their actions are held, and its free look
//! action turns only the head while held. A game locks a tier from its
//! own source with [`Character::tier_locks`], holds a drain from its own
//! rules with [`Character::held_drains`], stops the player's input
//! reaching the character (it still falls and collides) with
//! [`Character::input_holds`], and suspends the character while it sits
//! in a vehicle with [`CharacterMotion::suspend`]. The runner declares
//! the same operations as commands (`character-lock-tier`,
//! `character-unlock-tier`, `character-start-drain`,
//! `character-stop-drain`, `character-hold-input`,
//! `character-release-input`, `character-suspend`, `character-resume`),
//! so routes and agents reach them too.
//!
//! Mouse look reaches the character whenever play has the cursor; input
//! contexts do not gate it, because it is not an input action a context
//! can list. A game stops it with an input hold, which covers the
//! movement and stance actions too.

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::system::SystemParam;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use steelgum::character::{
    CharacterMotor, CharacterProfile, DRAINING_STATE, GROUNDED_STATE, HOLD_INPUT_COMMAND,
    INPUT_HOLDS_STATE, InputHolds, Intent, LOCK_TIER_COMMAND, LOCKED_TIERS_STATE, MOTION_STATE,
    MotorEvent, RELEASE_INPUT_COMMAND, RESUME_COMMAND, SPEED_STATE, STAMINA_STATE, STANCE_STATE,
    START_DRAIN_COMMAND, STOP_DRAIN_COMMAND, SUSPEND_COMMAND, TIER_STATE, TierLocks,
    UNLOCK_TIER_COMMAND, VIEW_STATE,
};
use steelgum::declaration::DeclarationBuilder;
use steelgum::input::ActionId;
use steelgum_physics::{CharacterQueries, ColliderFilter};

use super::camera::{CameraSubject, SubjectLook};
use super::capture::ShotStage;
use super::cursor::CursorCapture;
use super::logic::{SceneLogic, Subject};
use super::session::Session;
use super::state::{GameState, RunnerApp};
use crate::input::{InputActions, InputActionsSystems};
use crate::live_reload::{LiveReloadApp, ReloadRejected, Reloaded};

mod collision;
mod profiles;
mod requests;

pub use collision::SceneCollision;
pub use profiles::CharacterProfiles;
use profiles::Controls;

/// What the game set up in [`super::GameSetup::characters`].
#[derive(Clone, Debug, Default)]
pub(crate) struct CharacterSetup {
    /// Profiles the game ships, by ID, for projects that list none.
    pub defaults: BTreeMap<String, CharacterProfile>,
}

/// Declare the state the runner publishes for the player character.
pub(crate) fn declare(declaration: &mut DeclarationBuilder) {
    declaration
        .state(STANCE_STATE)
        .state(MOTION_STATE)
        .state(TIER_STATE)
        .state(SPEED_STATE)
        .state(STAMINA_STATE)
        .state(GROUNDED_STATE)
        .state(DRAINING_STATE)
        .state(LOCKED_TIERS_STATE)
        .state(INPUT_HOLDS_STATE)
        .state(VIEW_STATE)
        .command(LOCK_TIER_COMMAND)
        .command(UNLOCK_TIER_COMMAND)
        .command(START_DRAIN_COMMAND)
        .command(STOP_DRAIN_COMMAND)
        .command(SUSPEND_COMMAND)
        .command(RESUME_COMMAND)
        .command(HOLD_INPUT_COMMAND)
        .command(RELEASE_INPUT_COMMAND);
}

/// Marks the game's player: the runner moves it by the named profile.
/// Spawn it with a `Transform` at the body's centre, facing its yaw.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct Character {
    /// The `data_documents` ID of a `steelgum.character-profile`, or of a
    /// profile the game ships with `GameSetup::default_character_profile`.
    pub profile: String,
    /// The player's own look sensitivity, multiplying the profile's: 1 is
    /// as authored, lower while aiming down a sight.
    pub look_scale: f32,
    /// Tiers the game locks from its own sources, such as a carried load.
    /// The profile's `controls.tier_locks` add locks from held actions.
    pub tier_locks: TierLocks,
    /// Stamina drains the game holds from its own rules, by drain ID,
    /// beside those the profile's actions hold.
    pub held_drains: BTreeSet<String>,
    /// Sources stopping the player's input reaching the character, such as
    /// an overview camera or a knockdown. It still falls and collides.
    pub input_holds: InputHolds,
}

impl Character {
    pub fn new(profile: &str) -> Self {
        Self {
            profile: profile.to_owned(),
            look_scale: 1.,
            tier_locks: TierLocks::default(),
            held_drains: BTreeSet::new(),
            input_holds: InputHolds::default(),
        }
    }
}

/// The runner's movement state for a [`Character`], added on its first tick.
#[derive(Component, Clone, Debug)]
pub struct CharacterMotion {
    motor: CharacterMotor,
    /// Where the character started and its facing, for a restart.
    start: ([f32; 3], f32),
    /// What it stood on and where that was, to carry it on a moving lift.
    platform: Option<(String, [f32; 3])>,
    /// The tiers locked on the last tick, by actions and the game's sources.
    locked_tiers: BTreeSet<String>,
}

impl CharacterMotion {
    pub fn motor(&self) -> &CharacterMotor {
        &self.motor
    }

    /// Put the character back where it started, at rest.
    pub fn restart(&mut self) {
        let (feet, yaw) = self.start;
        self.place(feet, yaw, 0.);
    }

    /// Put the character's feet somewhere at rest, facing `yaw_degrees`
    /// and looking `pitch_degrees` up.
    pub fn place(&mut self, feet: [f32; 3], yaw_degrees: f32, pitch_degrees: f32) {
        self.motor.place(feet, yaw_degrees, pitch_degrees);
        self.platform = None;
    }

    /// Where the feet meet the ground, for posing a visible body: the
    /// motor's feet rest a small gap above it while grounded.
    pub fn ground_point(&self) -> [f32; 3] {
        self.motor.ground_point()
    }

    /// Take the character out of the world, as when it sits in a vehicle.
    /// The motor keeps its stance, look and stamina, and the runner stops
    /// moving the entity's `Transform`, so the game can seat it. Returns
    /// what happened, such as a drain stopping.
    pub fn suspend(&mut self) -> Vec<MotorEvent> {
        self.platform = None;
        self.motor.suspend()
    }

    /// Bring the character back at rest with its feet at `feet`, such as
    /// a vehicle's exit point, keeping its look.
    pub fn resume(&mut self, feet: [f32; 3]) {
        self.motor.resume(feet);
        self.platform = None;
    }
}

/// Something a character did this tick, such as jumping or landing, for
/// the game's sounds and effects.
#[derive(Message, Clone, Debug, PartialEq)]
pub struct CharacterEvent {
    pub entity: Entity,
    pub event: MotorEvent,
}

/// The `FixedUpdate` systems that move characters. Run rules that read
/// where a character is after them.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CharacterSystems;

/// Input gathered every frame for the next fixed tick.
#[derive(Resource, Default)]
struct PendingInput {
    look_degrees: [f32; 2],
    look_pixels: [f32; 2],
    pressed: Vec<ActionId>,
}

/// Add the character controller. Profiles load and their actions are
/// checked here, so a broken profile stops the game before it starts.
pub(crate) fn plugin(
    app: &mut App,
    setup: &CharacterSetup,
    root: Option<&std::path::Path>,
) -> Result<(), String> {
    let map = app
        .world()
        .get_resource::<InputActions>()
        .map(InputActions::map);
    let profiles = CharacterProfiles::load(root, &setup.defaults, map)?;
    app.insert_resource(profiles)
        .init_resource::<PendingInput>()
        .add_message::<CharacterEvent>()
        .add_systems(PreUpdate, gather_input.after(InputActionsSystems))
        .add_systems(
            FixedUpdate,
            (collision::follow_logic, attach, requests::apply, drive)
                .chain()
                .in_set(CharacterSystems),
        )
        .stage_shots(place_for_shots)
        .publish_state(publish)
        .on_reload::<CharacterProfile, _>(reload);
    Ok(())
}

/// Latch this frame's presses and look turns for the next fixed tick.
fn gather_input(
    input: Option<Res<InputActions>>,
    session: Res<Session>,
    capture: Res<CursorCapture>,
    mouse: Option<Res<AccumulatedMouseMotion>>,
    profiles: Res<CharacterProfiles>,
    characters: Query<&Character>,
    mut pending: ResMut<PendingInput>,
) {
    let (Some(input), Ok(character)) = (input, characters.single()) else {
        return;
    };
    if !capture.playing() {
        return;
    }
    let [yaw, pitch] = input.look_degrees();
    pending.look_degrees[0] += yaw;
    pending.look_degrees[1] += pitch;
    if let Some(mouse) = mouse
        && !session.scripted()
    {
        pending.look_pixels[0] += mouse.delta.x;
        pending.look_pixels[1] += mouse.delta.y;
    }
    let Some(loaded) = profiles.loaded(&character.profile) else {
        return;
    };
    for action in loaded.controls.presses() {
        if input.just_pressed(action) && !pending.pressed.contains(&action) {
            pending.pressed.push(action);
        }
    }
}

/// Give each new character its motor and make it the logic's subject.
fn attach(
    mut commands: Commands,
    profiles: Res<CharacterProfiles>,
    added: Query<(Entity, &Character, &Transform), Without<CharacterMotion>>,
    mut missing: Local<Vec<String>>,
) {
    for (entity, character, transform) in &added {
        let Some(profile) = profiles.get(&character.profile) else {
            if !missing.contains(&character.profile) {
                steelgum::log::error(format_args!(
                    "Character profile {:?} is not a steelgum.character-profile document the project lists, nor one the game ships, so the character does not move",
                    character.profile
                ));
                missing.push(character.profile.clone());
            }
            continue;
        };
        let start = profile
            .stance(&profile.start_stance)
            .map_or(0., |stance| stance.shape.height());
        let [x, y, z] = transform.translation.to_array();
        let feet = [x, y - start / 2., z];
        let (yaw, _, _) = transform.rotation.to_euler(EulerRot::YXZ);
        let motor = CharacterMotor::new(profile, feet, yaw.to_degrees());
        let subject = subject(profile, &motor);
        commands.entity(entity).insert((
            CharacterMotion {
                motor,
                start: (feet, yaw.to_degrees()),
                platform: None,
                locked_tiers: BTreeSet::new(),
            },
            subject,
        ));
    }
}

/// What a fixed tick reads besides the character.
#[derive(SystemParam)]
struct TickInput<'w> {
    time: Res<'w, Time>,
    input: Option<Res<'w, InputActions>>,
    capture: Res<'w, CursorCapture>,
    pending: ResMut<'w, PendingInput>,
    profiles: Res<'w, CharacterProfiles>,
    logic: Option<Res<'w, SceneLogic>>,
    collision: Option<Res<'w, SceneCollision>>,
}

/// What `drive` moves: the character, its motion, its entity's place and
/// scene logic view, and the camera eye a rig reads, when it has one.
type Driven = (
    Entity,
    &'static Character,
    &'static mut CharacterMotion,
    &'static mut Transform,
    &'static mut Subject,
    Option<&'static mut CameraSubject>,
);

/// Step the player character's motor one tick.
fn drive(
    mut tick: TickInput,
    mut characters: Query<Driven>,
    mut events: MessageWriter<CharacterEvent>,
    mut warned: Local<bool>,
) {
    let pending = std::mem::take(&mut *tick.pending);
    let count = characters.iter().count();
    if count > 1 && !*warned {
        steelgum::log::error(
            "Steelgum runner: more than one entity is a Character, so none is driven",
        );
        *warned = true;
    }
    let Ok((entity, character, mut motion, mut transform, mut subject, camera)) =
        characters.single_mut()
    else {
        return;
    };
    let (Some(loaded), Some(collision)) =
        (tick.profiles.loaded(&character.profile), tick.collision)
    else {
        return;
    };
    let profile = &*loaded.profile;
    let mut intent = character.input_holds.filter(intent(
        tick.input.as_deref(),
        &tick.capture,
        &loaded.controls,
        &pending,
    ));
    intent.look_scale = character.look_scale;
    intent
        .locked_tiers
        .extend(character.tier_locks.tiers().map(str::to_owned));
    motion.locked_tiers.clone_from(&intent.locked_tiers);
    intent.drains.extend(character.held_drains.iter().cloned());
    intent.carry = carry(&mut motion, tick.logic.as_deref());
    let world = CharacterQueries {
        colliders: collision.colliders(),
        filter: ColliderFilter::All,
    };
    let seconds = tick.time.delta_secs();
    let happened = motion.motor.step(profile, &intent, &world, seconds);
    events.write_batch(
        happened
            .into_iter()
            .map(|event| CharacterEvent { entity, event }),
    );
    // A suspended character's entity is the game's to place, as in a seat.
    if !motion.motor.suspended() {
        place_transform(&motion.motor, profile, &mut transform);
        *subject = self::subject(profile, &motion.motor);
    }
    if let Some(mut camera) = camera
        && let Some((eye_height, look)) = follow_camera(&motion.motor, profile, &transform)
        && (camera.eye_height, camera.look) != (eye_height, look)
    {
        camera.eye_height = eye_height;
        camera.look = look;
    }
}

/// The eye height and look a character's motor gives its camera subject
/// this tick: the eye at its stance eye and the look along its view. A
/// suspended character gives none, since its entity is the game's to
/// place, as in a seat.
fn follow_camera(
    motor: &CharacterMotor,
    profile: &CharacterProfile,
    transform: &Transform,
) -> Option<(f32, SubjectLook)> {
    if motor.suspended() {
        return None;
    }
    Some((
        eye_height(motor, profile, transform),
        SubjectLook::Degrees(view_look(motor)),
    ))
}

/// Where the character looks, as yaw and pitch in degrees: the one place
/// the camera reads the motor's view direction. It includes the head's
/// free look turn, so a glance turns the view while the body keeps its
/// facing.
fn view_look(motor: &CharacterMotor) -> [f32; 2] {
    motor.view_angles()
}

/// The eye's height above the body centre the transform sits at, which a
/// camera rig adds to the subject's origin. It follows the stance.
fn eye_height(motor: &CharacterMotor, profile: &CharacterProfile, transform: &Transform) -> f32 {
    motor.eye(profile)[1] - transform.translation.y
}

/// The intent from the profile's actions, when play input is live.
fn intent(
    input: Option<&InputActions>,
    capture: &CursorCapture,
    controls: &Controls,
    pending: &PendingInput,
) -> Intent {
    let mut intent = Intent {
        look_degrees: pending.look_degrees,
        look_pixels: pending.look_pixels,
        ..Intent::default()
    };
    let Some(input) = input.filter(|_| capture.playing()) else {
        return intent;
    };
    intent.movement = [
        input.axis(controls.left, controls.right),
        input.axis(controls.back, controls.forward),
    ];
    intent.jump = controls
        .jump
        .is_some_and(|jump| pending.pressed.contains(&jump));
    intent.toggle_stance = controls
        .stances
        .iter()
        .find(|(_, action)| pending.pressed.contains(action))
        .map(|(stance, _)| stance.clone());
    intent.tier = controls
        .tiers
        .iter()
        .find(|(_, action)| input.pressed(*action))
        .map(|(tier, _)| tier.clone());
    intent.locked_tiers = controls
        .tier_locks
        .iter()
        .filter(|(_, actions)| actions.iter().any(|action| input.pressed(*action)))
        .map(|(tier, _)| tier.clone())
        .collect();
    intent.free_look = controls
        .free_look
        .is_some_and(|action| input.pressed(action));
    intent.drains = controls
        .drains
        .iter()
        .filter(|(_, actions)| actions.iter().all(|action| input.pressed(*action)))
        .map(|(drain, _)| drain.clone())
        .collect();
    intent
}

/// How far the object the character stands on moved since the last tick.
fn carry(motion: &mut CharacterMotion, logic: Option<&SceneLogic>) -> [f32; 3] {
    let Some(logic) = logic else {
        return [0.; 3];
    };
    let now = motion.motor.ground().and_then(|id| {
        let object = logic.scene().object(id)?;
        Some((id.to_owned(), logic.position(object)))
    });
    let moved = platform_motion(motion.platform.as_ref(), now.as_ref());
    motion.platform = now;
    moved
}

/// How far the platform moved between two ticks: nothing when the
/// character stepped onto another object or off the ground.
fn platform_motion(
    before: Option<&(String, [f32; 3])>,
    now: Option<&(String, [f32; 3])>,
) -> [f32; 3] {
    match (before, now) {
        (Some((before, from)), Some((after, to))) if before == after => {
            std::array::from_fn(|axis| to[axis] - from[axis])
        }
        _ => [0.; 3],
    }
}

/// The entity's transform: the body's centre, turned to its facing.
fn place_transform(motor: &CharacterMotor, profile: &CharacterProfile, transform: &mut Transform) {
    let center = Vec3::from_array(motor.body(profile).center());
    let rotation = Quat::from_rotation_y(motor.yaw_degrees().to_radians());
    if transform.translation != center {
        transform.translation = center;
    }
    if transform.rotation != rotation {
        transform.rotation = rotation;
    }
}

/// The scene logic's view of the body: its shape's extent along the world
/// axes at its facing.
fn subject(profile: &CharacterProfile, motor: &CharacterMotor) -> Subject {
    let [width, height, depth] = motor.shape(profile).half_extents();
    let (sin, cos) = motor.yaw_degrees().to_radians().sin_cos();
    let (sin, cos) = (sin.abs(), cos.abs());
    Subject {
        half_extents: Vec3::new(width * cos + depth * sin, height, width * sin + depth * cos),
    }
}

/// Put the character where the capture shot stands it, facing its view.
fn place_for_shots(
    stage: Res<ShotStage>,
    profiles: Res<CharacterProfiles>,
    mut characters: Query<(&Character, &mut CharacterMotion, &mut Transform)>,
) {
    if !stage.placing() {
        return;
    }
    let [x, z] = stage.shot.position;
    let [yaw, pitch] = stage.view_degrees();
    for (character, mut motion, mut transform) in &mut characters {
        let Some(profile) = profiles.get(&character.profile) else {
            continue;
        };
        let feet = [x, motion.motor.feet()[1], z];
        motion.place(feet, yaw, pitch);
        place_transform(&motion.motor, profile, &mut transform);
    }
}

fn publish(
    profiles: Res<CharacterProfiles>,
    characters: Query<(&Character, &CharacterMotion)>,
    mut state: ResMut<GameState>,
) {
    let Ok((character, motion)) = characters.single() else {
        return;
    };
    let Some(profile) = profiles.get(&character.profile) else {
        return;
    };
    let motor = &motion.motor;
    state.set(STANCE_STATE, &motor.stance().to_owned());
    state.set(MOTION_STATE, &motor.phase());
    state.set(TIER_STATE, &motor.tier().to_owned());
    state.set(SPEED_STATE, &motor.speed());
    state.set(STAMINA_STATE, &motor.stamina(profile));
    state.set(GROUNDED_STATE, &motor.grounded());
    state.set(
        DRAINING_STATE,
        &motor.draining().map(str::to_owned).collect::<Vec<_>>(),
    );
    state.set(
        LOCKED_TIERS_STATE,
        &motion.locked_tiers.iter().cloned().collect::<Vec<_>>(),
    );
    state.set(
        INPUT_HOLDS_STATE,
        &character
            .input_holds
            .sources()
            .map(str::to_owned)
            .collect::<Vec<_>>(),
    );
    state.set(VIEW_STATE, &motor.view_angles());
}

/// Apply an edited profile to every character that uses it. A profile
/// that names an action the input map lacks is rejected, and the last
/// valid one keeps moving the character.
fn reload(
    mut reloads: MessageReader<Reloaded<CharacterProfile>>,
    input: Option<Res<InputActions>>,
    mut profiles: ResMut<CharacterProfiles>,
    mut characters: Query<(&Character, &mut CharacterMotion)>,
    mut rejected: MessageWriter<ReloadRejected>,
) {
    let map = input.as_deref().map(InputActions::map);
    for reload in reloads.read() {
        match profiles.replace(&reload.path, &reload.document, map) {
            Ok(changed) => {
                for (character, mut motion) in &mut characters {
                    if changed.contains(&character.profile) {
                        motion.motor.refit(&reload.document);
                    }
                }
                steelgum::log::info(format_args!(
                    "Steelgum reloaded character profile {}",
                    reload.path.display()
                ));
            }
            Err(reason) => {
                steelgum::log::warn(format_args!(
                    "Steelgum live reload kept the last valid character profile: {reason}"
                ));
                rejected.write(ReloadRejected {
                    path: reload.path.clone(),
                    reason,
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "character_tests.rs"]
mod tests;

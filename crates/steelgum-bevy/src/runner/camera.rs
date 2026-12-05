//! Camera rigs in a running game: the runner drives the game's 3D camera
//! from the project's camera profile (`steelgum::camera`).
//!
//! When the project lists a `steelgum.camera-profile` document, the runner
//! spawns one camera marked [`RigCamera`] and places it every frame, in
//! `PostUpdate` before transforms propagate, from the entity marked
//! [`CameraSubject`]: its `Transform` gives the origin, its `look` where
//! the subject looks (the transform's facing or yaw and pitch of its own),
//! and `eye_height` raises the eye above the origin. Joints a rig names
//! are found below the subject or below another entity, such as a posed
//! body kept apart from the subject. The game switches rig and view mode
//! with [`CameraRequest`] messages and reads the result from
//! [`ActiveCamera`]. A capture shot's
//! `rig` picks the rig while the shot is placed, and a shot without one
//! shows the default rig. The runner publishes the active rig and mode as
//! the declared state `camera.rig` and `camera.fov_mode`.
//!
//! Hidden parts follow [`layers`]: meshes the game marks with
//! [`CameraRegion`], and [`SubjectMesh`] skinned meshes whose hidden joints
//! a first-person rig trims away. Lenses draw into images (see [`lens`]).
//! A shoulder rig casts against the game's [`CameraCollision`], or else the
//! scene's solid objects where its logic has them. The rig and lens
//! cameras draw out to the displayed scene's `far_clip` (see [`clip`]).
//!
//! The project's profile wins; a bundled game played in a project without
//! one ships its own through `GameSetup::default_camera`. Without either
//! the runner adds no camera, and the game keeps its own.

use std::path::{Path, PathBuf};

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use steelgum::camera::{
    BoxProbe, CameraInput, CameraPose, CameraProfile, CameraRuntime, CollisionProbe,
    FOV_MODE_STATE, FovMode, NoCollision, RIG_STATE, Rig, SubjectPose, UnknownRig, subject_pose,
    yaw_pitch,
};
use steelgum::error_chain::ErrorChain;

use super::capture::ShotStage;
use super::logic::SceneLogic;
use super::session::Project;
use super::setup::GameSetup;
use super::state::{GameState, RunnerApp, RunnerSystems};
use crate::live_reload::{LiveReloadApp, ReloadRejected, Reloaded};

mod clip;
pub mod layers;
mod lens;
mod trim;

pub use layers::LayerPlan;
pub use lens::LensCamera;

/// The entity the camera follows: the game's player, or whatever it
/// views. A game keeps exactly one while a rig needs it. Its `Transform`
/// is read as world space, so it must be a top-level entity.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct CameraSubject {
    /// The eye's height above the entity's origin, in metres. A character
    /// controller keeps it up to date, for example per stance.
    pub eye_height: f32,
    /// Where the subject looks.
    pub look: SubjectLook,
    /// Where the joints a rig names, such as a `head` eye, are found.
    pub joints: JointSearch,
}

/// Where a [`CameraSubject`] looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SubjectLook {
    /// Along the subject entity's forward axis, from its `Transform`.
    Facing,
    /// Yaw and pitch in degrees (yaw 0 looks towards -Z, pitch up
    /// positive), for a subject whose body does not turn with its look,
    /// such as a body that only yaws while the head also pitches.
    Degrees([f32; 2]),
}

/// Where a [`CameraSubject`]'s joints are found: among the named entities
/// below an entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointSearch {
    /// Below the subject entity itself.
    Subject,
    /// Below another entity, such as a posed body model kept apart from
    /// the subject's collision box.
    Under(Entity),
}

/// The camera the runner drives.
#[derive(Component, Clone, Copy, Debug)]
pub struct RigCamera;

/// Marks a mesh as part of a named region of the subject's body, such as
/// `head`, which a first-person rig can leave out.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CameraRegion(pub String);

/// Marks a skinned mesh of the subject's own body: a first-person rig that
/// hides joints sees a twin of it without them.
#[derive(Component, Clone, Copy, Debug)]
pub struct SubjectMesh;

/// What a game asks of the camera. Read in `PostUpdate`, so a request
/// written during `Update` shows in the same frame.
#[derive(Message, Clone, Debug, PartialEq)]
pub enum CameraRequest {
    /// Switch to the rig with this ID, blending its field of view in.
    UseRig(String),
    /// Switch view mode: default, aim or zoom.
    UseMode(FovMode),
}

/// What blocks a shoulder camera, when the game has better geometry than
/// the scene's solid boxes, such as a physics world.
#[derive(Resource)]
pub struct CameraCollision(pub Box<dyn CollisionProbe + Send + Sync>);

/// The running camera: its input (rig, look and view mode), the smoothing
/// state that follows it, and this frame's solved pose.
#[derive(Resource)]
pub struct ActiveCamera {
    runtime: CameraRuntime,
    /// What the camera shows. Game requests and capture shots change it,
    /// and the look follows the subject each frame; the runner publishes
    /// its rig and mode.
    input: CameraInput,
    /// The project-relative profile file, for live reload, or `None` for
    /// the game's default profile.
    path: Option<PathBuf>,
    pose: Option<CameraPose>,
}

impl ActiveCamera {
    /// The active rig's ID.
    pub fn rig(&self) -> &str {
        &self.input.rig
    }

    pub fn mode(&self) -> FovMode {
        self.input.mode
    }

    /// This frame's camera input, the value a networked client would solve
    /// the camera from with the subject's pose.
    pub fn input(&self) -> &CameraInput {
        &self.input
    }

    /// The active rig.
    fn active_rig(&self) -> Result<&Rig, UnknownRig> {
        let profile = self.runtime.profile();
        profile
            .rig_index(&self.input.rig)
            .map(|index| &profile.rigs[index])
    }

    pub fn runtime(&self) -> &CameraRuntime {
        &self.runtime
    }

    /// Where the camera is this frame, once it has been placed.
    pub fn pose(&self) -> Option<&CameraPose> {
        self.pose.as_ref()
    }
}

/// Where the camera runs in `PostUpdate`. Game systems that read
/// [`ActiveCamera::pose`] for the current frame run after it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CameraSystems;

/// Drives the game's camera from the project's camera profile. The runner
/// adds it to every game; see the module documentation.
pub struct CameraPlugin {
    profile: Option<(Option<PathBuf>, CameraProfile)>,
    /// Whether frames are drawn, so lenses need cameras and images.
    renders: bool,
}

impl CameraPlugin {
    /// `profile` is the camera profile with its project-relative path, or
    /// no path for a game's default profile.
    pub fn new(profile: Option<(Option<PathBuf>, CameraProfile)>, renders: bool) -> Self {
        Self { profile, renders }
    }

    /// The layers the sun must light besides the game's own: the hidden
    /// regions and the full subject body, so they keep their shadows.
    pub fn lit_layers(&self) -> Vec<usize> {
        self.profile
            .as_ref()
            .map(|(_, profile)| LayerPlan::new(profile).lit())
            .into_iter()
            .flatten()
            .collect()
    }
}

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CameraRequest>();
        let Some((path, profile)) = &self.profile else {
            return;
        };
        let runtime = match CameraRuntime::new(profile.clone()) {
            Ok(runtime) => runtime,
            Err(error) => {
                // Profile validation already checked the default rig.
                steelgum::log::error(format_args!(
                    "Steelgum runner: the camera profile: {}",
                    ErrorChain(&error)
                ));
                return;
            }
        };
        app.insert_resource(ActiveCamera {
            input: runtime.default_input(),
            runtime,
            path: path.clone(),
            pose: None,
        })
        .insert_resource(LayerPlan::new(profile))
        .configure_sets(
            PostUpdate,
            CameraSystems
                .before(TransformSystems::Propagate)
                .before(RunnerSystems::PublishState),
        )
        .add_systems(Startup, spawn_camera)
        .add_systems(
            PostUpdate,
            (
                stage_rig,
                apply_requests,
                solve,
                clip::clip_far,
                show_layers,
            )
                .chain()
                .in_set(CameraSystems),
        )
        .add_systems(PostUpdate, (place_regions, trim::subject_meshes))
        .publish_state(publish)
        .on_reload::<CameraProfile, _>(reload);
        if self.renders {
            lens::plugin(app, profile);
        }
    }
}

/// The camera profile a run uses: the project's, with its path, or else
/// the game's default profile, or none.
pub(crate) fn chosen_profile(
    setup: &GameSetup,
    project: Option<&Project>,
) -> Result<Option<(Option<PathBuf>, CameraProfile)>, String> {
    if let Some(project) = project
        && let Some((path, profile)) = steelgum::camera::load_profile(&project.root)
            .map_err(|message| format!("The camera profile: {message}"))?
    {
        return Ok(Some((Some(path), profile)));
    }
    let Some(text) = setup.default_camera else {
        return Ok(None);
    };
    steelgum::camera::parse_profile(text, Path::new("."), Path::new("default camera profile"))
        .map(|profile| Some((None, profile)))
        .map_err(|message| format!("The game's default camera profile: {message}"))
}

fn spawn_camera(mut commands: Commands, plan: Res<LayerPlan>) {
    // `show_layers` gives it the active rig's layers on its first frame.
    commands.spawn((
        RigCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection::default()),
        Transform::default(),
        plan.unhidden(),
    ));
}

/// While a capture shot is placed, show it through its rig, or the
/// default rig, settled at once on its first frame.
fn stage_rig(stage: Option<Res<ShotStage>>, mut active: ResMut<ActiveCamera>) {
    let Some(stage) = stage else {
        return;
    };
    if !stage.placing() {
        return;
    }
    // The shot list was checked against the profile's rigs before the run.
    active.input.rig = match &stage.shot.rig {
        Some(rig) => rig.clone(),
        None => active.runtime.profile().default_rig.clone(),
    };
    if stage.starting() {
        active.runtime.settle();
    }
}

fn apply_requests(mut requests: MessageReader<CameraRequest>, mut active: ResMut<ActiveCamera>) {
    for request in requests.read() {
        match request {
            CameraRequest::UseRig(rig) => match active.runtime.profile().rig_index(rig) {
                Ok(_) => active.input.rig.clone_from(rig),
                Err(error) => steelgum::log::error(format_args!(
                    "Steelgum runner: the game asked for a camera rig: {}",
                    ErrorChain(&error)
                )),
            },
            CameraRequest::UseMode(mode) => active.input.mode = *mode,
        }
    }
}

/// Problems reported once each, so a missing subject does not fill the log.
#[derive(Default)]
struct Reported(Vec<String>);

impl Reported {
    fn once(&mut self, message: String) {
        if !self.0.contains(&message) {
            steelgum::log::error(format_args!("Steelgum runner: {message}"));
            self.0.push(message);
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "a Bevy system takes each query and resource it reads as a parameter"
)]
fn solve(
    time: Res<Time>,
    mut active: ResMut<ActiveCamera>,
    collision: Option<Res<CameraCollision>>,
    logic: Option<Res<SceneLogic>>,
    subjects: Query<(Entity, &Transform, &CameraSubject), Without<RigCamera>>,
    joints: Query<(&Name, &GlobalTransform)>,
    children: Query<&Children>,
    mut cameras: Query<(&mut Transform, &mut Projection), With<RigCamera>>,
    mut reported: Local<Reported>,
) {
    let rig = match active.active_rig() {
        Ok(rig) => rig.clone(),
        Err(error) => {
            reported.once(ErrorChain(&error).to_string());
            return;
        }
    };
    let subject = if rig.needs_subject() {
        let Ok((entity, transform, subject)) = subjects.single() else {
            reported.once(format!(
                "camera rig {:?} follows the entity marked CameraSubject, and there are {} of them; the game must keep exactly one",
                active.rig(),
                subjects.iter().count()
            ));
            return;
        };
        let root = match subject.joints {
            JointSearch::Subject => entity,
            JointSearch::Under(body) => body,
        };
        let joint = |name: &str| {
            children
                .iter_descendants(root)
                .filter_map(|child| joints.get(child).ok())
                .find(|(joint, _)| joint.as_str() == name)
                .map(|(_, global)| global.translation())
        };
        active.input.look_degrees = match subject.look {
            SubjectLook::Facing => yaw_pitch(transform.rotation),
            SubjectLook::Degrees(look) => look,
        };
        match subject_pose(&rig, transform.translation, subject.eye_height, joint) {
            Ok(pose) => pose,
            Err(message) => {
                reported.once(format!("camera rig {:?}: {message}", active.rig()));
                return;
            }
        }
    } else {
        // An orbit round a fixed point reads nothing from a subject.
        SubjectPose {
            origin: Vec3::ZERO,
            eye: Vec3::ZERO,
        }
    };
    let scene_solids;
    let probe: &dyn CollisionProbe = match (&collision, &logic) {
        (Some(collision), _) => collision.0.as_ref(),
        (None, Some(logic)) => {
            scene_solids = BoxProbe::camera_blockers(logic.scene(), logic.logic());
            &scene_solids
        }
        // No scene and no game geometry: nothing to collide with.
        (None, None) => &NoCollision,
    };
    let input = active.input.clone();
    let pose = match active
        .runtime
        .solve(&subject, &input, probe, time.delta_secs())
    {
        Ok(pose) => pose,
        Err(error) => {
            reported.once(ErrorChain(&error).to_string());
            return;
        }
    };
    for (mut transform, mut projection) in &mut cameras {
        *transform = Transform::from_translation(pose.position).with_rotation(pose.rotation);
        if let Projection::Perspective(perspective) = &mut *projection {
            perspective.fov = pose.fov_degrees.to_radians();
            perspective.near = pose.near_clip;
        }
    }
    active.pose = Some(pose);
}

/// Give the rig camera the layers of the active rig.
fn show_layers(
    mut commands: Commands,
    active: Res<ActiveCamera>,
    plan: Res<LayerPlan>,
    cameras: Query<(Entity, Option<&RenderLayers>), With<RigCamera>>,
) {
    let Ok(rig) = active.active_rig() else {
        // `solve` reported the unknown rig.
        return;
    };
    let wanted = plan.camera(rig);
    for (camera, layers) in &cameras {
        if layers != Some(&wanted) {
            commands.entity(camera).insert(wanted.clone());
        }
    }
}

/// Move newly marked region meshes onto their region's layer.
fn place_regions(
    mut commands: Commands,
    plan: Res<LayerPlan>,
    regions: Query<(Entity, &CameraRegion), Added<CameraRegion>>,
    mut reported: Local<Reported>,
) {
    for (entity, region) in &regions {
        match plan.region(&region.0) {
            Some(layer) => {
                commands.entity(entity).insert(RenderLayers::layer(layer));
            }
            None => reported.once(format!(
                "camera region {:?} is hidden by no rig of the camera profile, so every camera shows it",
                region.0
            )),
        }
    }
}

fn publish(active: Res<ActiveCamera>, mut state: ResMut<GameState>) {
    state.set(RIG_STATE, &active.rig().to_owned());
    state.set(FOV_MODE_STATE, &active.mode());
}

/// An edited profile replaces the running one. The input keeps its rig
/// while the new profile has it, and otherwise goes to the default rig.
fn reload(
    mut reloads: MessageReader<Reloaded<CameraProfile>>,
    mut active: ResMut<ActiveCamera>,
    mut plan: ResMut<LayerPlan>,
    mut rejected: MessageWriter<ReloadRejected>,
) {
    for reload in reloads.read() {
        if active.path.as_deref() != Some(reload.path.as_path()) {
            continue;
        }
        match active
            .runtime
            .replace_profile(CameraProfile::clone(&reload.document))
        {
            Ok(()) => {
                *plan = LayerPlan::new(&reload.document);
                if reload.document.rig(&active.input.rig).is_none() {
                    active.input.rig.clone_from(&reload.document.default_rig);
                }
            }
            Err(error) => {
                let reason = ErrorChain(&error).to_string();
                steelgum::log::warn(format_args!(
                    "Steelgum live reload kept the last camera profile: {}: {reason}",
                    reload.path.display()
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
mod tests;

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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy::transform::TransformSystems;
use steelgum::camera::{
    CameraInput, CameraPose, CameraProfile, CameraRuntime, CollisionProbe, EYE_STATE, EyeSource,
    FOV_MODE_STATE, FovMode, INSIDE_SUBJECT_STATE, Lens, OrbitView, RIG_STATE, Rig, UnknownRig,
};
use steelgum_platform::error_chain::ErrorChain;

use super::session::Project;
use super::setup::GameSetup;
use super::state::{GameState, RunnerApp, RunnerSystems};
use crate::live_reload::{LiveReloadApp, ReloadRejected, Reloaded};

mod clip;
mod eyepiece;
pub mod layers;
mod lens;
mod place;
mod requests;
mod trim;

pub use layers::LayerPlan;
pub use lens::LensCamera;
pub(crate) use lens::screen_on_bound_model;

/// The entity the camera follows: the game's player, or whatever it
/// views. A game keeps exactly one while a rig needs it. Its `Transform`
/// is read as world space, so it must be a top-level entity.
#[derive(Component, Clone, Debug, PartialEq)]
pub struct CameraSubject {
    /// The eye's height above the entity's origin, in metres. A character
    /// controller keeps it up to date, for example per stance.
    pub eye_height: f32,
    /// Where the subject looks.
    pub look: SubjectLook,
    /// Where the joints a rig names, such as a `head` eye, are found.
    pub joints: JointSearch,
    /// Named points in world space the game or an engine module that
    /// poses the body supplies each frame, such as an eye on a held item's
    /// sight line or a held item's grip, for `subject_point` eyes and
    /// orbit centres. Empty when it supplies none.
    pub points: BTreeMap<String, Vec3>,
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
    /// Show the active orbit rig from this yaw, pitch and distance, kept
    /// within its limits, as a drag round a character asks. A change of
    /// rig drops it; a rig that is not an orbit refuses it.
    Orbit(OrbitView),
    /// Set how many times a lens enlarges, from 1 to 100, such as the
    /// magnification of the optic the subject holds now.
    LensMagnification { lens: String, magnification: f32 },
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
    /// Where this frame's eye came from.
    eye: EyeSource,
    /// Lens magnifications the game asked for by lens ID, in place of each
    /// lens's own. A profile reload drops them.
    magnifications: BTreeMap<String, f32>,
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

    /// Where this frame's eye came from: the subject's eye height, a
    /// joint, or the eye height for a missing joint.
    pub fn eye(&self) -> EyeSource {
        self.eye
    }

    /// Where the camera is this frame, once it has been placed.
    pub fn pose(&self) -> Option<&CameraPose> {
        self.pose.as_ref()
    }

    /// How many times `lens` enlarges now: the magnification the game
    /// asked for, or the lens's own until it asks.
    pub fn magnification(&self, lens: &Lens) -> f32 {
        match self.magnifications.get(&lens.id) {
            Some(asked) => *asked,
            None => lens.magnification,
        }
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

impl CameraPlugin {
    /// Each lens that shows its image on a scene object, as lens and object IDs.
    pub(crate) fn screen_objects(&self) -> Vec<(&str, &str)> {
        let Some((_, profile)) = &self.profile else {
            return Vec::new();
        };
        profile
            .lenses
            .iter()
            .filter_map(|lens| match &lens.display {
                steelgum::camera::LensDisplay::Object { object } => {
                    Some((lens.id.as_str(), object.as_str()))
                }
                _ => None,
            })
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
                steelgum_platform::log::error(format_args!(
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
            eye: EyeSource::Subject,
            magnifications: BTreeMap::new(),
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
                requests::stage_rig,
                requests::apply_requests,
                place::solve,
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

/// Problems reported once each, so a missing subject does not fill the log.
#[derive(Default)]
struct Reported(Vec<String>);

impl Reported {
    fn once(&mut self, message: String) {
        if !self.0.contains(&message) {
            steelgum_platform::log::error(format_args!("Steelgum runner: {message}"));
            self.0.push(message);
        }
    }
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
    let inside = active.pose().is_some_and(|pose| pose.inside_subject);
    let wanted = if inside {
        plan.inside()
    } else {
        plan.camera(rig)
    };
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
    state.set(EYE_STATE, &active.eye);
    state.set(
        INSIDE_SUBJECT_STATE,
        &active.pose().is_some_and(|pose| pose.inside_subject),
    );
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
                active.magnifications.clear();
                if reload.document.rig(&active.input.rig).is_none() {
                    active.input.rig.clone_from(&reload.document.default_rig);
                }
            }
            Err(error) => {
                let reason = ErrorChain(&error).to_string();
                steelgum_platform::log::warn(format_args!(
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

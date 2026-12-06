//! Camera rigs: how a game's camera follows its subject.
//!
//! A project's camera profile, a document of the registered kind
//! `steelgum.camera-profile` listed in `steelgum.json` `data_documents`,
//! names its rigs: a first-person camera at the subject's eye or a joint,
//! with parts of the subject's own body hidden from it; a shoulder camera
//! that walls pull in and that tightens while aiming; and an orbit, such as
//! an overview of a room. Each rig has a field of view per view mode
//! (default, aim and zoom) and blends between them. Lenses draw a second
//! camera into an image a surface shows, such as an optic or a screen.
//!
//! This module has no renderer: [`CameraRuntime`] solves the camera from
//! the subject's pose and a [`CollisionProbe`], deterministically, and
//! `steelgum_bevy::runner::CameraPlugin` drives a Bevy camera from it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::declaration::StateKey;
use crate::identity::valid_label;
use crate::kinds::{
    EngineKind, FileBase, KindContext, KindId, Location, Migration, NamedFile, NamedFiles, Problem,
    Scope, TextLayout, Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

mod blend;
pub mod hidden;
mod lens;
mod migration;
mod mount;
mod orbit;
mod probe;
mod rig;
mod runtime;
mod shoulder;
mod solve;

pub use blend::Blend;
pub use lens::{
    Eyepiece, Lens, LensDisplay, LensShown, LensView, MAGNIFICATION, Reticle, TARGET_SIDE,
};
pub use mount::{Anchors, EyeAnchors, MountPose};
pub use orbit::OrbitView;
pub use probe::{BoxProbe, SolidBox};
pub use rig::{
    EyePoint, EyeSource, FirstPerson, FovMode, FovModes, HiddenParts, MAX_SHOULDER_SPOTS,
    MountLook, Orbit, OrbitCenter, OrbitPullIn, Rig, RigView, Shoulder, ShoulderFallback,
    ShoulderSpot, ShoulderSpots, WhenMissing,
};
pub use runtime::{CameraRuntime, UnknownRig, subject_pose};
pub use shoulder::{ShoulderPlace, ShoulderState};
pub use solve::{
    CameraInput, CameraPose, CollisionProbe, NoCollision, SubjectPose, look_rotation, resolve_eye,
    view_rotation, yaw_pitch,
};

/// The registered kind ID, also written at the top of every profile.
pub const CAMERA_PROFILE_KIND: KindId = KindId::new("steelgum.camera-profile");
const CAMERA_PROFILE_VERSION: u32 = 4;
/// The most rigs one profile may hold.
pub const MAX_RIGS: usize = 32;
/// The most lenses one profile may hold.
pub const MAX_LENSES: usize = 8;
/// The most hidden regions across a profile's rigs: each takes a render layer.
pub const MAX_REGIONS: usize = 8;
/// The most different sets of hidden joints across a profile's rigs: each
/// takes a render layer and a trimmed twin of every subject mesh.
pub const MAX_JOINT_SETS: usize = 8;
/// The steepest pitch any rig reaches, in degrees either way.
pub const MAX_PITCH_DEGREES: f32 = 89.;

/// The active rig, as runners publish it.
pub const RIG_STATE: StateKey<String> =
    StateKey::new("camera.rig", "The ID of the active camera rig.");
/// The active view mode, as runners publish it.
pub const FOV_MODE_STATE: StateKey<FovMode> = StateKey::new(
    "camera.fov_mode",
    "The camera's view mode, which picks its field of view: default, aim or zoom.",
);

/// Where the camera's eye came from, as runners publish it.
pub const EYE_STATE: StateKey<EyeSource> = StateKey::new(
    "camera.eye",
    "Where the camera's eye is: subject (the subject's eye height), joint, or missing_joint (the eye height, because the subject lacks the joint the rig names).",
);

/// Whether the camera is inside the subject's body, as runners publish it.
pub const INSIDE_SUBJECT_STATE: StateKey<bool> = StateKey::new(
    "camera.inside_subject",
    "Whether surfaces pulled the camera inside the subject's body, so the body and its regions are hidden from it.",
);

/// A project's camera rigs and lenses.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CameraProfile {
    /// Always `steelgum.camera-profile`: camera profiles carry the file
    /// header from version 1.
    pub kind: String,
    pub version: u32,
    /// The rig the camera starts on, and the one a capture shot without a
    /// `rig` uses.
    pub default_rig: String,
    #[schemars(length(min = 1, max = MAX_RIGS))]
    pub rigs: Vec<Rig>,
    #[schemars(length(max = MAX_LENSES))]
    pub lenses: Vec<Lens>,
}

impl EngineKind for CameraProfile {
    const ID: KindId = CAMERA_PROFILE_KIND;
    const VERSION: u32 = CAMERA_PROFILE_VERSION;
    const LABEL: &'static str = "Camera profile";
    const DESCRIPTION: &'static str = "Named camera rigs a game switches between: first person at an eye point or joint with parts of the body hidden, a shoulder camera with collision pull-in and an aim offset, and an orbit or overview; each with default, aim and zoom fields of view and blend times. Also render-to-texture lenses such as optics, mirrors and screens.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![
            Migration {
                from: 1,
                upgrade: |value, _| migration::to_version_2(value),
            },
            Migration {
                from: 2,
                upgrade: |value, _| migration::to_version_3(value),
            },
            Migration {
                from: 3,
                upgrade: |value, _| migration::to_version_4(value),
            },
        ]
    }

    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        let mut problems = Vec::new();
        let mut problem = |pointer: String, message: String| {
            problems.push(Problem { pointer, message });
        };
        let mut rigs = BTreeSet::new();
        for (index, rig) in self.rigs.iter().enumerate() {
            let at = |field: &str| format!("/rigs/{index}{field}");
            if !valid_label(&rig.id) {
                problem(at("/id"), format!("{:?} must be a stable ID", rig.id));
            } else if !rigs.insert(rig.id.as_str()) {
                problem(at("/id"), format!("{:?} names two rigs", rig.id));
            }
            for (pointer, message) in check_view(&rig.view) {
                problem(at(&format!("/view{pointer}")), message);
            }
        }
        if !rigs.contains(self.default_rig.as_str()) {
            problem(
                "/default_rig".into(),
                format!("{:?} is not one of the profile's rigs", self.default_rig),
            );
        }
        if self.regions().len() > MAX_REGIONS {
            problem(
                "/rigs".into(),
                format!("the rigs hide more than {MAX_REGIONS} regions in all"),
            );
        }
        if self.joint_sets().len() > MAX_JOINT_SETS {
            problem(
                "/rigs".into(),
                format!("the rigs hide more than {MAX_JOINT_SETS} different sets of joints"),
            );
        }
        let mut lenses = BTreeSet::new();
        for (index, lens) in self.lenses.iter().enumerate() {
            let at = |field: &str| format!("/lenses/{index}{field}");
            if !valid_label(&lens.id) {
                problem(at("/id"), format!("{:?} must be a stable ID", lens.id));
            } else if !lenses.insert(lens.id.as_str()) {
                problem(at("/id"), format!("{:?} names two lenses", lens.id));
            }
            if !lens
                .target_size
                .iter()
                .all(|side| TARGET_SIDE.contains(side))
            {
                problem(
                    at("/target_size"),
                    format!(
                        "each side must be from {} to {} pixels",
                        TARGET_SIDE.start(),
                        TARGET_SIDE.end()
                    ),
                );
            }
            let objects = [
                match &lens.view {
                    LensView::Object { object } => Some(("/view/object", object)),
                    LensView::ActiveCamera => None,
                },
                match &lens.display {
                    LensDisplay::Object { object } => Some(("/display/object", object)),
                    LensDisplay::Overlay { .. } => None,
                },
            ];
            for (field, object) in objects.into_iter().flatten() {
                if !valid_label(object) {
                    problem(at(field), format!("{object:?} must be a scene object ID"));
                }
            }
            if let LensDisplay::Overlay {
                eyepiece:
                    Eyepiece::Round {
                        reticle: Reticle::Image { path },
                        ..
                    },
                ..
            } = &lens.display
                && !reticle_path(path)
            {
                problem(
                    at("/display/eyepiece/reticle/path"),
                    format!("{path:?} must be a .png path inside the assets folder"),
                );
            }
        }
        problems
    }

    fn named_files(&self) -> Vec<NamedFile> {
        let mut files = Vec::new();
        for (index, lens) in self.lenses.iter().enumerate() {
            if let LensDisplay::Overlay {
                eyepiece:
                    Eyepiece::Round {
                        reticle: Reticle::Image { path },
                        ..
                    },
                ..
            } = &lens.display
            {
                files.push(NamedFile::path(
                    format!("/lenses/{index}/display/eyepiece/reticle/path"),
                    PathBuf::from(path),
                    FileBase::Assets,
                ));
            }
        }
        files
    }
}

/// Whether `path` names a PNG inside the assets folder, without leaving it.
fn reticle_path(path: &str) -> bool {
    path.ends_with(".png") && crate::project::validate_relative(Path::new(path)).is_ok()
}

/// Rules a rig's view breaks, as pointers below `/view` and messages.
fn check_view(view: &RigView) -> Vec<(String, String)> {
    let mut problems = Vec::new();
    let limits = |pointer: &str, [low, high]: [f32; 2], problems: &mut Vec<_>| {
        let range = -MAX_PITCH_DEGREES..=MAX_PITCH_DEGREES;
        if !(range.contains(&low) && range.contains(&high) && low <= high) {
            problems.push((
                pointer.to_owned(),
                format!(
                    "needs the lowest and highest pitch within ±{MAX_PITCH_DEGREES}°, lowest first"
                ),
            ));
        }
    };
    match view {
        RigView::FirstPerson(rig) => {
            problems.extend(check_eye(&rig.eye));
            if let Some(region) = rig.hidden.regions.iter().find(|name| !valid_label(name)) {
                problems.push((
                    "/hidden/regions".into(),
                    format!("{region:?} must be a stable ID"),
                ));
            }
            if rig
                .hidden
                .joints
                .iter()
                .any(|joint| joint.trim().is_empty())
            {
                problems.push((
                    "/hidden/joints".into(),
                    "joint names must not be empty".into(),
                ));
            }
        }
        RigView::Shoulder(rig) => {
            if matches!(rig.pivot, EyePoint::Mount { .. }) {
                problems.push((
                    "/pivot".into(),
                    "a shoulder camera pivots on the subject, not on a mount".into(),
                ));
            }
            problems.extend(
                check_eye(&rig.pivot)
                    .into_iter()
                    .map(|(pointer, message)| (pointer.replacen("/eye", "/pivot", 1), message)),
            );
            limits(
                "/pitch_limits_degrees",
                rig.pitch_limits_degrees,
                &mut problems,
            );
            let [nearest, reach] = rig.converge_metres;
            if !(nearest > 0. && nearest <= reach && reach <= 100_000.) {
                problems.push((
                    "/converge_metres".into(),
                    "needs the nearest and farthest distance, above 0, nearest first".into(),
                ));
            }
            if let ShoulderFallback::Spots(spots) = &rig.fallback {
                problems.extend(check_spots(spots));
            }
        }
        RigView::Orbit(rig) => {
            limits(
                "/pitch_limits_degrees",
                rig.pitch_limits_degrees,
                &mut problems,
            );
            let [low, high] = rig.pitch_limits_degrees;
            if !(low..=high).contains(&rig.pitch_degrees) {
                problems.push((
                    "/pitch_degrees".into(),
                    format!("{} is outside the pitch limits", rig.pitch_degrees),
                ));
            }
            let [nearest, farthest] = rig.distance_limits_metres;
            if !(nearest >= MIN_ORBIT_DISTANCE
                && nearest <= rig.distance
                && rig.distance <= farthest
                && farthest <= MAX_ORBIT_DISTANCE)
            {
                problems.push((
                    "/distance_limits_metres".into(),
                    format!(
                        "needs the nearest and farthest distance from {MIN_ORBIT_DISTANCE} to {MAX_ORBIT_DISTANCE} m, nearest first, with the distance between them"
                    ),
                ));
            }
            if let OrbitCenter::Eye { eye } = &rig.center {
                problems.extend(
                    check_eye(eye)
                        .into_iter()
                        .map(|(pointer, message)| (format!("/center{pointer}"), message)),
                );
            }
        }
    }
    problems
}

/// The nearest and farthest an orbit camera may be from its centre, in
/// metres, as its `distance` schema says.
const MIN_ORBIT_DISTANCE: f32 = 0.1;
const MAX_ORBIT_DISTANCE: f32 = 10_000.;

/// Rules an eye point breaks, as pointers below the view and messages.
fn check_eye(eye: &EyePoint) -> Vec<(String, String)> {
    match eye {
        EyePoint::Subject => Vec::new(),
        EyePoint::Joint { joint, .. } if joint.trim().is_empty() => {
            vec![("/eye/joint".into(), "must name a joint".into())]
        }
        EyePoint::Joint { .. } => Vec::new(),
        EyePoint::Midpoint { joints, .. } => joints
            .iter()
            .enumerate()
            .filter(|(_, joint)| joint.trim().is_empty())
            .map(|(index, _)| (format!("/eye/joints/{index}"), "must name a joint".into()))
            .collect(),
        EyePoint::SubjectPoint { point, .. } if !valid_label(point) => vec![(
            "/eye/point".into(),
            format!("{point:?} must be a stable ID"),
        )],
        EyePoint::SubjectPoint { .. } => Vec::new(),
        EyePoint::Mount { object, .. } if !valid_label(object) => vec![(
            "/eye/object".into(),
            format!("{object:?} must be a scene object's stable ID"),
        )],
        EyePoint::Mount { .. } => Vec::new(),
    }
}

/// The shortest offset a fallback spot may have, in metres: a spot needs a
/// direction from the eye to be cast along and scored.
const MIN_SPOT_OFFSET: f32 = 0.05;

/// Rules a shoulder rig's fallback spots break, as pointers below the
/// view and messages.
fn check_spots(spots: &ShoulderSpots) -> Vec<(String, String)> {
    let mut problems = Vec::new();
    let mut ids = BTreeSet::new();
    for (index, spot) in spots.spots.iter().enumerate() {
        let at = |field: &str| format!("/fallback/spots/{index}{field}");
        if !valid_label(&spot.id) {
            problems.push((at("/id"), format!("{:?} must be a stable ID", spot.id)));
        } else if !ids.insert(spot.id.as_str()) {
            problems.push((at("/id"), format!("{:?} names two spots", spot.id)));
        }
        for (field, offset) in [("/offset", spot.offset), ("/aim_offset", spot.aim_offset)] {
            if glam::Vec3::from_array(offset).length() < MIN_SPOT_OFFSET {
                problems.push((
                    at(field),
                    format!("must reach at least {MIN_SPOT_OFFSET} m from the eye"),
                ));
            }
        }
    }
    problems
}

impl CameraProfile {
    /// The index of the rig with this ID.
    pub fn rig_index(&self, id: &str) -> Result<usize, UnknownRig> {
        self.rigs
            .iter()
            .position(|rig| rig.id == id)
            .ok_or_else(|| UnknownRig {
                rig: id.to_owned(),
                known: self.rig_names().join(", "),
            })
    }

    pub fn rig(&self, id: &str) -> Option<&Rig> {
        self.rigs.iter().find(|rig| rig.id == id)
    }

    pub fn rig_names(&self) -> Vec<String> {
        self.rigs.iter().map(|rig| rig.id.clone()).collect()
    }

    /// Every region a rig hides, sorted, each once. A runner gives each
    /// its own render layer in this order.
    pub fn regions(&self) -> Vec<&str> {
        let regions: BTreeSet<&str> = self
            .rigs
            .iter()
            .filter_map(|rig| match &rig.view {
                RigView::FirstPerson(view) => Some(&view.hidden.regions),
                RigView::Shoulder(_) | RigView::Orbit(_) => None,
            })
            .flatten()
            .map(String::as_str)
            .collect();
        regions.into_iter().collect()
    }

    /// Whether a rig can find its camera inside the subject's body, so a
    /// runner keeps the subject's meshes apart to hide them then.
    pub fn hides_subject_inside(&self) -> bool {
        self.rigs.iter().any(|rig| match &rig.view {
            RigView::Shoulder(view) => view.hide_subject_metres > 0.,
            RigView::FirstPerson(_) | RigView::Orbit(_) => false,
        })
    }

    /// Every different set of hidden joints, in rig order, each once. A
    /// runner draws one trimmed twin of each subject mesh per set.
    pub fn joint_sets(&self) -> Vec<JointSet> {
        let mut sets: Vec<JointSet> = Vec::new();
        for rig in &self.rigs {
            if let Some(set) = JointSet::of(rig)
                && !sets.contains(&set)
            {
                sets.push(set);
            }
        }
        sets
    }
}

/// Joints a rig leaves out, sorted, with the weight that hides a vertex.
#[derive(Clone, Debug, PartialEq)]
pub struct JointSet {
    pub joints: Vec<String>,
    pub joint_weight: f32,
}

impl JointSet {
    /// The joints `rig` hides, or `None` when it hides none.
    pub fn of(rig: &Rig) -> Option<Self> {
        let RigView::FirstPerson(view) = &rig.view else {
            return None;
        };
        if view.hidden.joints.is_empty() {
            return None;
        }
        let joints: BTreeSet<&String> = view.hidden.joints.iter().collect();
        Some(Self {
            joints: joints.into_iter().cloned().collect(),
            joint_weight: view.hidden.joint_weight,
        })
    }
}

/// Why the project's camera profile could not be loaded. Each failure
/// carries its own context, so callers show it as it is.
#[derive(Debug, thiserror::Error)]
pub enum ProfileLoadError {
    /// The project's documents could not be listed, so no profile was
    /// looked for. The source says why, such as a game kind whose schema
    /// is missing.
    #[error("could not list the project's documents to find its camera profile")]
    Documents(#[source] Box<crate::documents::DocumentError>),
    /// The listed profile is unreadable or invalid.
    #[error("the camera profile is invalid: {problem}")]
    Invalid { problem: String },
    /// The project lists more than one profile.
    #[error(
        "the project lists more than one camera profile ({} and {}); a project has at most one",
        first.display(),
        second.display()
    )]
    Several { first: PathBuf, second: PathBuf },
}

/// The project's camera profile, loaded and checked, with its path: `None`
/// when the project lists none. A project lists at most one, because a
/// game could not tell which rigs it means.
pub fn load_profile(root: &Path) -> Result<Option<(PathBuf, CameraProfile)>, ProfileLoadError> {
    let listed: Vec<PathBuf> = crate::documents::registered(root)
        .map_err(|error| ProfileLoadError::Documents(Box::new(error)))?
        .into_iter()
        .filter(|(_, kind)| kind == CAMERA_PROFILE_KIND.as_str())
        .map(|(path, _)| path)
        .collect();
    match listed.as_slice() {
        [] => Ok(None),
        [path] => load_profile_file(root, path)
            .map(|profile| Some((path.clone(), profile)))
            .map_err(|problem| ProfileLoadError::Invalid { problem }),
        [first, second, ..] => Err(ProfileLoadError::Several {
            first: first.clone(),
            second: second.clone(),
        }),
    }
}

/// One camera profile file, checked.
pub fn load_profile_file(root: &Path, path: &Path) -> Result<CameraProfile, String> {
    let shown = |error: &(dyn std::error::Error + 'static)| {
        format!("{}: {}", path.display(), ErrorChain(error))
    };
    let file = crate::project::resolve_project_path(root, path).map_err(|error| shown(&error))?;
    let text = std::fs::read_to_string(&file).map_err(|error| shown(&error))?;
    parse_profile(&text, root, path)
}

/// A camera profile's text, checked as the document `path` of the project
/// at `root`, such as the profile a bundled game ships in its binary.
pub fn parse_profile(text: &str, root: &Path, path: &Path) -> Result<CameraProfile, String> {
    let shown = |error: &(dyn std::error::Error + 'static)| {
        format!("{}: {}", path.display(), ErrorChain(error))
    };
    let value = crate::json_text::parse_value(text.as_bytes()).map_err(|error| shown(&error))?;
    crate::kinds::load::<CameraProfile>(
        value,
        &KindContext {
            root,
            document: path,
            named_files: NamedFiles::Skip,
        },
    )
    .map_err(|error| shown(&error))
}

/// The rig IDs a capture shot may name in this project: none without a
/// camera profile.
pub fn rig_names(root: &Path) -> Result<Vec<String>, ProfileLoadError> {
    Ok(load_profile(root)?
        .map(|(_, profile)| profile.rig_names())
        .into_iter()
        .flatten()
        .collect())
}

#[cfg(test)]
mod orbit_tests;
#[cfg(test)]
mod shoulder_tests;
#[cfg(test)]
mod solve_tests;
#[cfg(test)]
mod tests;

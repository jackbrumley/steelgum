//! Skeletal animation for any game, without a renderer.
//!
//! - A [`Skeleton`] is a list of joints: names, parents and rest transforms
//!   relative to the parent, as a glTF skin defines them.
//! - A [`Clip`] holds keyframe curves of local transforms by joint name, an
//!   optional root motion curve and optional attachment tracks, such as a
//!   held weapon.
//! - Sampling a clip at a time gives a [`Pose`]: one local transform per
//!   joint, the root transform and the placed attachments.
//! - [`Skeleton::world`] turns a pose into joint world matrices. Multiplying
//!   those by a mesh's inverse bind matrices skins any mesh whose skin names
//!   the same joints, so a body and its garments share one pose.
//!
//! Clips are stored in local space, as glTF animations are, so blending,
//! layering and inverse kinematics can work on them later. Games that solve
//! poses procedurally in world space build clips with [`ClipBuilder`], which
//! converts to local space. Clips are saved as Steelgum animation clip files
//! ([`ClipFile`], `.clip.json`), or read straight from a GLB's animations by
//! `steelgum-model`.
//!
//! Procedural animation poses a biped [`figure::Figure`] rather than joints:
//! [`locomotion`] walks, runs, crouches and crawls it from a character's
//! movement, [`ik`] bends its limbs and fits its feet to the ground, and
//! [`retarget`] drives any skeleton's joints from it through a rig map.

use std::collections::HashMap;

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

mod builder;
mod clip;
pub mod figure;
mod file;
pub mod hold;
pub mod ik;
pub mod locomotion;
pub mod retarget;
#[cfg(test)]
mod test_rigs;
#[cfg(test)]
mod tests;

pub use builder::{ClipBuilder, Placement, WorldAttachment, WorldFrame};
pub use clip::{AttachmentTrack, Clip, Curve, Interpolation, TransformTrack};
pub use file::{CLIP_EXTENSION, CLIP_VERSION, ClipFile};

/// An animation, skeleton or clip file that breaks the rules.
#[derive(Debug, thiserror::Error)]
pub enum AnimationError {
    #[error("Could not read {path}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Invalid(String),
    #[error("could not write the animation clip")]
    Write(#[source] serde_json::Error),
}

/// A data document of an animation kind, by data document ID or project
/// path, loaded and checked.
pub(crate) fn load_document<T: crate::kinds::EngineKind>(
    root: &std::path::Path,
    name: &str,
) -> Result<T, String> {
    use steelgum_platform::error_chain::ErrorChain;
    let document = crate::documents::resolve(root, name)
        .map_err(|error| format!("{name}: {}", ErrorChain(&error)))?;
    let path = document.path;
    let shown = |error: &(dyn std::error::Error + 'static)| {
        format!("{}: {}", path.display(), ErrorChain(error))
    };
    let file = crate::project::resolve_project_path(root, &path).map_err(|error| shown(&error))?;
    let text = std::fs::read(&file).map_err(|error| shown(&error))?;
    let value = crate::json_text::parse_value(&text).map_err(|error| shown(&error))?;
    crate::kinds::load::<T>(
        value,
        &crate::kinds::KindContext {
            root,
            document: &path,
            named_files: crate::kinds::NamedFiles::Check,
        },
    )
    .map_err(|error| shown(&error))
}

pub(crate) fn invalid(message: impl Into<String>) -> AnimationError {
    AnimationError::Invalid(message.into())
}

/// Translation, rotation (quaternion `[x, y, z, w]`) and scale.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    #[serde(default)]
    pub translation: Vec3,
    #[serde(default = "identity")]
    pub rotation: Quat,
    #[serde(default = "unit")]
    pub scale: Vec3,
}

fn identity() -> Quat {
    Quat::IDENTITY
}

fn unit() -> Vec3 {
    Vec3::ONE
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    pub fn from_matrix(matrix: Mat4) -> Self {
        let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
        Self {
            translation,
            rotation: rotation.normalize(),
            scale,
        }
    }

    pub(crate) fn is_valid(&self) -> bool {
        self.translation.is_finite()
            && self.scale.is_finite()
            && self.rotation.is_finite()
            && self.rotation.length() > 1e-6
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    pub name: String,
    /// Index of the parent joint, always lower than this joint's own.
    pub parent: Option<usize>,
    /// The rest transform relative to the parent joint, or to the skeleton's
    /// space for a root joint.
    pub rest: Transform,
}

/// Joints in parent-before-child order, with unique names.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Skeleton {
    joints: Vec<Joint>,
    #[serde(skip)]
    index: HashMap<String, usize>,
}

impl Skeleton {
    pub fn new(joints: Vec<Joint>) -> Result<Self, AnimationError> {
        if joints.is_empty() {
            return Err(invalid("A skeleton needs at least one joint"));
        }
        let mut index = HashMap::new();
        for (number, joint) in joints.iter().enumerate() {
            if joint.name.is_empty() {
                return Err(invalid(format!("Joint {number} has no name")));
            }
            if index.insert(joint.name.clone(), number).is_some() {
                return Err(invalid(format!("Two joints are named {:?}", joint.name)));
            }
            if joint.parent.is_some_and(|parent| parent >= number) {
                return Err(invalid(format!(
                    "Joint {} must come after its parent",
                    joint.name
                )));
            }
            if !joint.rest.is_valid() {
                return Err(invalid(format!(
                    "Joint {} has an invalid rest transform",
                    joint.name
                )));
            }
        }
        Ok(Self { joints, index })
    }

    pub fn joints(&self) -> &[Joint] {
        &self.joints
    }

    pub fn joint(&self, name: &str) -> Option<usize> {
        self.index.get(name).copied()
    }

    /// The index of a joint, or an error naming similar joints.
    pub fn require(&self, name: &str) -> Result<usize, AnimationError> {
        self.joint(name).ok_or_else(|| invalid(self.unknown(name)))
    }

    /// An error message for a joint name the skeleton lacks, listing close matches.
    pub fn unknown(&self, name: &str) -> String {
        let wanted = name.to_lowercase();
        let stem = wanted.split(['_', '.', '-', ' ']).next().unwrap_or(&wanted);
        let close: Vec<&str> = self
            .joints
            .iter()
            .map(|joint| joint.name.as_str())
            .filter(|candidate| {
                let candidate = candidate.to_lowercase();
                (!stem.is_empty() && candidate.contains(stem)) || wanted.contains(&candidate)
            })
            .take(12)
            .collect();
        if close.is_empty() {
            format!("The skeleton has no joint named {name:?}")
        } else {
            format!(
                "The skeleton has no joint named {name:?}. Similar joints: {}",
                close.join(", ")
            )
        }
    }

    /// The pose with every joint at rest.
    pub fn rest_pose(&self) -> Pose {
        Pose {
            joints: self.joints.iter().map(|joint| joint.rest).collect(),
            root: Transform::IDENTITY,
            attachments: Vec::new(),
        }
    }

    /// Each joint's world matrix: the root transform, then each parent in turn.
    pub fn world(&self, pose: &Pose) -> Vec<Mat4> {
        let root = pose.root.matrix();
        let mut world: Vec<Mat4> = Vec::with_capacity(self.joints.len());
        for (joint, local) in self.joints.iter().zip(&pose.joints) {
            let parent = joint.parent.map_or(root, |parent| world[parent]);
            world.push(parent * local.matrix());
        }
        world
    }

    /// The local pose that places each joint at the given matrix in the
    /// body's own space, without root motion.
    pub fn local_from_world(&self, world: &[Mat4]) -> Vec<Transform> {
        self.joints
            .iter()
            .zip(world)
            .map(|(joint, matrix)| {
                let parent = joint.parent.map_or(Mat4::IDENTITY, |parent| world[parent]);
                Transform::from_matrix(parent.inverse() * *matrix)
            })
            .collect()
    }

    /// An attachment's world matrix, given the pose and its joint world matrices.
    pub fn attachment_world(pose: &Pose, attachment: &PosedAttachment, world: &[Mat4]) -> Mat4 {
        let parent = attachment
            .parent
            .map_or_else(|| pose.root.matrix(), |joint| world[joint]);
        parent * attachment.transform.matrix()
    }
}

impl<'de> Deserialize<'de> for Skeleton {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Joints {
            joints: Vec<Joint>,
        }
        let Joints { joints } = Joints::deserialize(deserializer)?;
        Self::new(joints).map_err(serde::de::Error::custom)
    }
}

/// A skeleton's pose at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Local transform per joint, in skeleton order.
    pub joints: Vec<Transform>,
    /// Where the whole skeleton stands: the clip's root motion, or identity.
    /// Joints and attachments are relative to it, so a viewer can play a
    /// clip on the spot by resetting it.
    pub root: Transform,
    pub attachments: Vec<PosedAttachment>,
}

/// An attachment placed for one pose.
#[derive(Clone, Debug, PartialEq)]
pub struct PosedAttachment {
    pub name: String,
    pub asset: std::path::PathBuf,
    /// The joint it follows, or `None` when `transform` is relative to the
    /// root, in the body's own space.
    pub parent: Option<usize>,
    pub transform: Transform,
}

impl Pose {
    /// The same pose without its root motion, standing at the origin.
    pub fn in_place(mut self) -> Self {
        self.root = Transform::IDENTITY;
        self
    }

    /// Set one joint's local rotation, translation or both, by name.
    pub fn set_local(
        &mut self,
        skeleton: &Skeleton,
        name: &str,
        transform: impl FnOnce(&mut Transform),
    ) -> Result<(), AnimationError> {
        let joint = skeleton.require(name)?;
        transform(&mut self.joints[joint]);
        Ok(())
    }
}

/// Skinning matrices for a mesh whose skin lists `joint_names` with these
/// inverse bind matrices, posed by `world` on `skeleton`. Joints are matched
/// by name, so garments made on the same skeleton bind to it.
pub fn skinning_matrices(
    skeleton: &Skeleton,
    world: &[Mat4],
    joint_names: &[String],
    inverse_bind: &[Mat4],
) -> Result<Vec<Mat4>, AnimationError> {
    let missing: Vec<&str> = joint_names
        .iter()
        .filter(|name| skeleton.joint(name).is_none())
        .map(String::as_str)
        .collect();
    if let Some(first) = missing.first() {
        return Err(invalid(format!(
            "The skin uses joints the skeleton lacks: {}. {}",
            missing.join(", "),
            skeleton.unknown(first)
        )));
    }
    Ok(joint_names
        .iter()
        .zip(inverse_bind)
        .map(|(name, inverse)| world[skeleton.index[name]] * *inverse)
        .collect())
}

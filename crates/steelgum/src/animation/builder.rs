//! Build a clip from poses a game solved in world space.
//!
//! A game that poses a skeleton procedurally knows each joint's placement in
//! the character's own space rather than relative to its parent. The
//! builder converts every frame to local space, the clip's canonical form.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use glam::{Mat4, Quat, Vec3};

use super::{
    AnimationError, AttachmentTrack, Clip, Curve, Skeleton, Transform, TransformTrack, invalid,
};

/// One solved frame.
#[derive(Clone, Debug, Default)]
pub struct WorldFrame {
    /// Seconds from the start; frames must come in increasing time order.
    pub time: f32,
    /// The character's travel at this time: root translation, and rotation such as yaw.
    pub root: Transform,
    /// Joint placements by name, in the character's own space: posed at the
    /// origin, without `root`. Any order; any subset. Joints left out hold
    /// their rest pose relative to their parent.
    pub joints: Vec<(String, Transform)>,
    pub attachments: Vec<WorldAttachment>,
}

/// An attachment's placement in one frame.
#[derive(Clone, Debug)]
pub struct WorldAttachment {
    pub name: String,
    pub asset: PathBuf,
    /// The joint it follows, or `None` to move with the root.
    pub parent: Option<String>,
    pub placement: Placement,
}

#[derive(Clone, Copy, Debug)]
pub enum Placement {
    /// Relative to the parent joint (or the root): a rigid grip offset.
    Local(Transform),
    /// In the character's own space, as a procedural solver produces it;
    /// converted to be relative to the parent joint.
    Character(Transform),
}

#[derive(Default)]
struct Keys {
    times: Vec<f32>,
    translations: Vec<Vec3>,
    rotations: Vec<Quat>,
    scales: Vec<Vec3>,
}

impl Keys {
    fn push(&mut self, time: f32, transform: Transform) {
        let mut rotation = transform.rotation.normalize();
        // Keep neighbouring keys on the same hemisphere so blending takes the short way.
        if self
            .rotations
            .last()
            .is_some_and(|previous| previous.dot(rotation) < 0.)
        {
            rotation = -rotation;
        }
        self.times.push(time);
        self.translations.push(transform.translation);
        self.rotations.push(rotation);
        self.scales.push(transform.scale);
    }

    fn track(self, scale: bool) -> TransformTrack {
        let curve = |values| Curve::new(self.times.clone(), values);
        let varies = self
            .scales
            .iter()
            .any(|value| (*value - Vec3::ONE).abs().max_element() > 1e-5);
        TransformTrack {
            translation: Some(curve(self.translations)),
            rotation: Some(Curve::new(self.times.clone(), self.rotations)),
            scale: (scale && varies).then(|| Curve::new(self.times.clone(), self.scales)),
        }
    }
}

struct AttachmentKeys {
    asset: PathBuf,
    parent: Option<String>,
    keys: Keys,
}

/// Collects world-space frames into a local-space [`Clip`].
pub struct ClipBuilder<'a> {
    skeleton: &'a Skeleton,
    name: String,
    joints: Vec<Keys>,
    named: BTreeSet<usize>,
    root: Keys,
    attachments: BTreeMap<String, AttachmentKeys>,
}

impl<'a> ClipBuilder<'a> {
    pub fn new(skeleton: &'a Skeleton, name: impl Into<String>) -> Self {
        Self {
            skeleton,
            name: name.into(),
            joints: skeleton.joints().iter().map(|_| Keys::default()).collect(),
            named: BTreeSet::new(),
            root: Keys::default(),
            attachments: BTreeMap::new(),
        }
    }

    /// Add one frame, converting its joints and attachments to local space.
    pub fn push_world_frame(&mut self, frame: WorldFrame) -> Result<&mut Self, AnimationError> {
        let time = frame.time;
        if !(time.is_finite() && time >= 0.) {
            return Err(invalid(
                "Frame time must be a finite number of seconds, 0 or more",
            ));
        }
        if self.root.times.last().is_some_and(|&last| time <= last) {
            return Err(invalid(format!(
                "Frame at {time} s is not after the previous frame; frames must be in time order"
            )));
        }
        if !frame.root.is_valid() {
            return Err(invalid(format!("Frame at {time} s has an invalid root")));
        }
        let skeleton = self.skeleton;
        let mut given: Vec<Option<Mat4>> = vec![None; skeleton.joints().len()];
        let mut unknown: Vec<&str> = Vec::new();
        let mut known = Vec::with_capacity(frame.joints.len());
        for (name, transform) in &frame.joints {
            match skeleton.joint(name) {
                Some(joint) => known.push((name, transform, joint)),
                None => unknown.push(name),
            }
        }
        if let Some(first) = unknown.first() {
            return Err(invalid(format!(
                "Frame at {time} s names joints the skeleton lacks: {}. {}",
                unknown.join(", "),
                skeleton.unknown(first)
            )));
        }
        for (name, transform, joint) in known {
            if !transform.is_valid() {
                return Err(invalid(format!(
                    "Frame at {time} s: joint {name} has an invalid transform"
                )));
            }
            if given[joint].replace(transform.matrix()).is_some() {
                return Err(invalid(format!(
                    "Frame at {time} s lists joint {name} twice"
                )));
            }
            self.named.insert(joint);
        }
        // Joints left out hold their rest pose under their (possibly moved) parent.
        let mut world: Vec<Mat4> = Vec::with_capacity(given.len());
        for (joint, placed) in skeleton.joints().iter().zip(&given) {
            let matrix = placed.unwrap_or_else(|| {
                joint.parent.map_or(Mat4::IDENTITY, |parent| world[parent]) * joint.rest.matrix()
            });
            world.push(matrix);
        }
        for (keys, local) in self
            .joints
            .iter_mut()
            .zip(skeleton.local_from_world(&world))
        {
            keys.push(time, local);
        }
        self.root.push(time, frame.root);
        for attachment in frame.attachments {
            self.push_attachment(time, attachment, &world)?;
        }
        Ok(self)
    }

    fn push_attachment(
        &mut self,
        time: f32,
        attachment: WorldAttachment,
        world: &[Mat4],
    ) -> Result<(), AnimationError> {
        let name = attachment.name;
        let parent = match &attachment.parent {
            Some(joint) => Some(self.skeleton.require(joint)?),
            None => None,
        };
        let local = match attachment.placement {
            Placement::Local(transform) => transform,
            Placement::Character(transform) => {
                let parent = parent.map_or(Mat4::IDENTITY, |joint| world[joint]);
                Transform::from_matrix(parent.inverse() * transform.matrix())
            }
        };
        if !local.is_valid() {
            return Err(invalid(format!(
                "Frame at {time} s: attachment {name} has an invalid transform"
            )));
        }
        let entry = self
            .attachments
            .entry(name.clone())
            .or_insert_with(|| AttachmentKeys {
                asset: attachment.asset.clone(),
                parent: attachment.parent.clone(),
                keys: Keys::default(),
            });
        if entry.asset != attachment.asset || entry.parent != attachment.parent {
            return Err(invalid(format!(
                "Attachment {name} changes its asset or parent joint at {time} s; use a new attachment name"
            )));
        }
        entry.keys.push(time, local);
        Ok(())
    }

    /// The clip, with curves for every joint any frame named, root motion
    /// when the root moved, and every attachment.
    pub fn finish(self) -> Result<Clip, AnimationError> {
        let Some(&duration) = self.root.times.last() else {
            return Err(invalid("A clip needs at least one frame"));
        };
        let joints = self
            .joints
            .into_iter()
            .enumerate()
            .filter(|(joint, _)| self.named.contains(joint))
            .map(|(joint, keys)| (self.skeleton.joints()[joint].name.clone(), keys.track(true)))
            .collect();
        let moves = self
            .root
            .translations
            .iter()
            .any(|translation| translation.length() > 1e-6)
            || self
                .root
                .rotations
                .iter()
                .any(|rotation| rotation.angle_between(Quat::IDENTITY) > 1e-6);
        let clip = Clip {
            name: self.name,
            duration,
            joints,
            root_motion: moves.then(|| self.root.track(false)),
            attachments: self
                .attachments
                .into_iter()
                .map(|(name, keys)| AttachmentTrack {
                    name,
                    asset: keys.asset,
                    parent: keys.parent,
                    transform: keys.keys.track(true),
                })
                .collect(),
        };
        clip.validate(self.skeleton)?;
        Ok(clip)
    }
}

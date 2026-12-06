//! Keyframe curves, clips and sampling.

use std::collections::BTreeMap;
use std::path::PathBuf;

use glam::{Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{AnimationError, Pose, PosedAttachment, Skeleton, Transform, invalid};
use steelgum_platform::error_chain::ErrorChain;

/// How a curve moves between keyframes.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    /// Translations and scales blend linearly; rotations by spherical
    /// linear interpolation along the shorter arc.
    #[default]
    Linear,
    /// Hold each keyframe until the next.
    Step,
}

impl Interpolation {
    fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// Keyframes of one value over time. Times are seconds in increasing order.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Curve<T> {
    pub times: Vec<f32>,
    pub values: Vec<T>,
    #[serde(default, skip_serializing_if = "Interpolation::is_linear")]
    pub interpolation: Interpolation,
}

/// A value that curves can blend.
pub trait Keyframe: Copy {
    fn blend(self, other: Self, share: f32) -> Self;
    fn valid(&self) -> bool;
}

impl Keyframe for Vec3 {
    fn blend(self, other: Self, share: f32) -> Self {
        self.lerp(other, share)
    }

    fn valid(&self) -> bool {
        self.is_finite()
    }
}

impl Keyframe for Quat {
    fn blend(self, other: Self, share: f32) -> Self {
        // `slerp` takes the shorter arc.
        self.normalize().slerp(other.normalize(), share).normalize()
    }

    fn valid(&self) -> bool {
        self.is_finite() && self.length() > 1e-6
    }
}

impl<T: Keyframe> Curve<T> {
    pub fn new(times: Vec<f32>, values: Vec<T>) -> Self {
        Self {
            times,
            values,
            interpolation: Interpolation::Linear,
        }
    }

    /// The value at `time`, holding the first and last keyframes outside the curve.
    pub fn sample(&self, time: f32) -> T {
        let next = self.times.partition_point(|&key| key <= time);
        if next == 0 {
            return self.values[0];
        }
        if next == self.times.len() {
            return self.values[next - 1];
        }
        let (start, end) = (self.times[next - 1], self.times[next]);
        match self.interpolation {
            Interpolation::Step => self.values[next - 1],
            Interpolation::Linear => {
                self.values[next - 1].blend(self.values[next], (time - start) / (end - start))
            }
        }
    }

    pub fn last_time(&self) -> f32 {
        self.times.last().copied().unwrap_or(0.)
    }

    fn check(&self, what: &str) -> Result<(), AnimationError> {
        if self.times.is_empty() {
            return Err(invalid(format!("{what} has no keyframes")));
        }
        if self.times.len() != self.values.len() {
            return Err(invalid(format!(
                "{what} has {} times but {} values",
                self.times.len(),
                self.values.len()
            )));
        }
        let mut previous = None;
        for &time in &self.times {
            if !(time.is_finite() && time >= 0.) {
                return Err(invalid(format!(
                    "{what} has a time that is not a finite number of seconds, 0 or more"
                )));
            }
            if previous.is_some_and(|previous| time <= previous) {
                return Err(invalid(format!(
                    "{what} has keyframes out of time order at {time} s"
                )));
            }
            previous = Some(time);
        }
        if let Some(index) = self.values.iter().position(|value| !value.valid()) {
            return Err(invalid(format!(
                "{what} has an invalid value at keyframe {index}"
            )));
        }
        Ok(())
    }
}

/// Curves for a transform's parts. A missing curve leaves that part at its base value.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TransformTrack {
    /// Vectors `[x, y, z]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Curve<[f32; 3]>>")]
    pub translation: Option<Curve<Vec3>>,
    /// Quaternions `[x, y, z, w]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Curve<[f32; 4]>>")]
    pub rotation: Option<Curve<Quat>>,
    /// Vectors `[x, y, z]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Curve<[f32; 3]>>")]
    pub scale: Option<Curve<Vec3>>,
}

impl TransformTrack {
    /// The transform at `time`, starting from `base` for parts without a curve.
    pub fn sample(&self, time: f32, base: Transform) -> Transform {
        Transform {
            translation: self
                .translation
                .as_ref()
                .map_or(base.translation, |curve| curve.sample(time)),
            rotation: self
                .rotation
                .as_ref()
                .map_or(base.rotation, |curve| curve.sample(time)),
            scale: self
                .scale
                .as_ref()
                .map_or(base.scale, |curve| curve.sample(time)),
        }
    }

    pub fn last_time(&self) -> f32 {
        [
            self.translation.as_ref().map(Curve::last_time),
            self.rotation.as_ref().map(Curve::last_time),
            self.scale.as_ref().map(Curve::last_time),
        ]
        .into_iter()
        .flatten()
        .fold(0., f32::max)
    }

    pub fn is_empty(&self) -> bool {
        self.translation.is_none() && self.rotation.is_none() && self.scale.is_none()
    }

    fn check(&self, what: &str) -> Result<(), AnimationError> {
        if let Some(curve) = &self.translation {
            curve.check(&format!("{what} translation"))?;
        }
        if let Some(curve) = &self.rotation {
            curve.check(&format!("{what} rotation"))?;
        }
        if let Some(curve) = &self.scale {
            curve.check(&format!("{what} scale"))?;
        }
        Ok(())
    }
}

/// A model carried along with the skeleton, such as a held weapon.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttachmentTrack {
    pub name: String,
    /// Project-relative model: `.glb`, `.gltf` or a preview model `.json`.
    pub asset: PathBuf,
    /// The joint it follows. Without one, `transform` is relative to the root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The attachment's transform relative to its parent, over time.
    pub transform: TransformTrack,
}

/// Keyframed local joint transforms, root motion and attachments.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub name: String,
    /// Seconds. Sampling holds the last keyframes after it.
    pub duration: f32,
    /// Local transform curves by joint name. Joints without one stay at rest.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joints: BTreeMap<String, TransformTrack>,
    /// The body's travel: the root's translation, and rotation such as yaw.
    /// Kept apart from the joints, so a clip can also play on the spot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_motion: Option<TransformTrack>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentTrack>,
}

impl Clip {
    /// Check keyframes, and that every joint the clip names is on `skeleton`.
    pub fn validate(&self, skeleton: &Skeleton) -> Result<(), AnimationError> {
        let clip = self.checked_name()?;
        let unknown: Vec<&str> = self
            .joints
            .keys()
            .chain(self.attachments.iter().filter_map(|a| a.parent.as_ref()))
            .filter(|name| skeleton.joint(name).is_none())
            .map(String::as_str)
            .collect();
        if let Some(first) = unknown.first() {
            return Err(invalid(format!(
                "Clip {clip} names joints the skeleton lacks: {}. {}",
                unknown.join(", "),
                skeleton.unknown(first)
            )));
        }
        self.check_tracks(clip)
    }

    /// Every rule [`Clip::validate`] checks that needs no skeleton: the
    /// name, the duration and every track's keyframes. The clip file kind
    /// checks these when it loads, before any skeleton is known.
    pub fn check_keyframes(&self) -> Result<(), AnimationError> {
        self.check_tracks(self.checked_name()?)
    }

    /// The clip's name, once it and the duration are valid.
    fn checked_name(&self) -> Result<&str, AnimationError> {
        let clip = &self.name;
        if clip.is_empty() {
            return Err(invalid("A clip needs a name"));
        }
        if !(self.duration.is_finite() && self.duration >= 0.) {
            return Err(invalid(format!(
                "Clip {clip}: duration must be a finite number of seconds, 0 or more"
            )));
        }
        Ok(clip)
    }

    fn check_tracks(&self, clip: &str) -> Result<(), AnimationError> {
        let mut latest: f32 = 0.;
        for (name, track) in &self.joints {
            track.check(&format!("Clip {clip}, joint {name}"))?;
            latest = latest.max(track.last_time());
        }
        if let Some(track) = &self.root_motion {
            track.check(&format!("Clip {clip}, root motion"))?;
            latest = latest.max(track.last_time());
        }
        let mut names = std::collections::BTreeSet::new();
        for attachment in &self.attachments {
            let what = format!("Clip {clip}, attachment {}", attachment.name);
            if attachment.name.is_empty() || !names.insert(attachment.name.as_str()) {
                return Err(invalid(format!(
                    "Clip {clip}: attachment names must be unique and not empty"
                )));
            }
            crate::project::validate_relative(&attachment.asset)
                .map_err(|error| invalid(format!("{what}: {}", ErrorChain(&error))))?;
            attachment.transform.check(&what)?;
            latest = latest.max(attachment.transform.last_time());
        }
        if latest > self.duration + 1e-4 {
            return Err(invalid(format!(
                "Clip {clip} has keyframes at {latest} s, after its {} s duration",
                self.duration
            )));
        }
        Ok(())
    }

    /// The pose at `time` seconds on a skeleton the clip was validated against.
    ///
    /// Times outside the clip hold its first or last keyframes; a viewer
    /// that loops wraps the time itself.
    pub fn sample(&self, skeleton: &Skeleton, time: f32) -> Pose {
        let mut pose = skeleton.rest_pose();
        for (name, track) in &self.joints {
            if let Some(joint) = skeleton.joint(name) {
                pose.joints[joint] = track.sample(time, skeleton.joints()[joint].rest);
            }
        }
        if let Some(track) = &self.root_motion {
            pose.root = track.sample(time, Transform::IDENTITY);
        }
        pose.attachments = self
            .attachments
            .iter()
            .map(|attachment| PosedAttachment {
                name: attachment.name.clone(),
                asset: attachment.asset.clone(),
                parent: attachment
                    .parent
                    .as_ref()
                    .and_then(|parent| skeleton.joint(parent)),
                transform: attachment.transform.sample(time, Transform::IDENTITY),
            })
            .collect();
        pose
    }
}

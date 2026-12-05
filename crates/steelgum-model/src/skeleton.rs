//! A glTF model's skins and animations as Steelgum skeletons and clips.
//!
//! The model's skeleton is every joint of every skin, parent before child.
//! Nodes above the root joints, such as an armature node, are folded into
//! the root joints' rest transforms, so the skeleton's space is the model's.
//! A glTF clip becomes a [`Clip`] with the same local curves, so clips made
//! in a modelling tool need no conversion.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Mat4, Quat, Vec3};
use steelgum::animation::{Clip, Curve, Interpolation, Joint, Skeleton, Transform, TransformTrack};

use crate::load::{self, Model, Property};
use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

/// Cubic spline curves are resampled to linear keys at this rate.
const CUBIC_SAMPLES_PER_SECOND: f32 = 60.;

impl Model {
    /// Every node's model-space matrix in the rest pose.
    pub fn rest_nodes(&self) -> Vec<Mat4> {
        let mut world = vec![Mat4::IDENTITY; self.nodes.len()];
        let mut stack: Vec<(usize, Mat4)> = (0..self.nodes.len())
            .filter(|&index| self.nodes[index].parent.is_none())
            .map(|index| (index, Mat4::IDENTITY))
            .collect();
        while let Some((index, parent)) = stack.pop() {
            world[index] = parent * self.nodes[index].local();
            for &child in &self.nodes[index].children {
                stack.push((child, world[index]));
            }
        }
        world
    }

    /// The nearest ancestor of `node` that is a joint.
    pub(crate) fn joint_ancestor(&self, node: usize, joints: &BTreeSet<usize>) -> Option<usize> {
        let mut current = self.nodes[node].parent;
        while let Some(parent) = current {
            if joints.contains(&parent) {
                return Some(parent);
            }
            current = self.nodes[parent].parent;
        }
        None
    }

    /// The skeleton formed by every skin's joints, in parent-before-child order.
    pub fn skeleton(&self) -> Result<Skeleton> {
        let joints: BTreeSet<usize> = self.joint_nodes().into_iter().collect();
        if joints.is_empty() {
            return Err(ModelError::invalid("The model has no skin, so no skeleton"));
        }
        let rest = self.rest_nodes();
        let order = self.joint_order(&joints);
        let position: BTreeMap<usize, usize> = order
            .iter()
            .enumerate()
            .map(|(index, &node)| (node, index))
            .collect();
        let list = order
            .iter()
            .map(|&node| {
                let parent = self.joint_ancestor(node, &joints);
                let local = match parent {
                    // Nodes between two joints fold into the child's rest transform.
                    Some(parent) => rest[parent].inverse() * rest[node],
                    None => rest[node],
                };
                Joint {
                    name: self.nodes[node].name.clone(),
                    parent: parent.map(|parent| position[&parent]),
                    rest: Transform::from_matrix(local),
                }
            })
            .collect();
        Skeleton::new(list).map_err(|error| ModelError::invalid(ErrorChain(&error).to_string()))
    }

    /// Joint nodes in depth-first order from the scene roots.
    fn joint_order(&self, joints: &BTreeSet<usize>) -> Vec<usize> {
        let mut order = Vec::new();
        let mut stack: Vec<usize> = (0..self.nodes.len())
            .filter(|&index| self.nodes[index].parent.is_none())
            .rev()
            .collect();
        while let Some(index) = stack.pop() {
            if joints.contains(&index) {
                order.push(index);
            }
            stack.extend(self.nodes[index].children.iter().rev());
        }
        order
    }

    /// The names of the model's animation clips.
    pub fn clip_names(&self) -> Vec<&str> {
        self.animations
            .iter()
            .map(|animation| animation.name.as_str())
            .collect()
    }

    /// One of the model's animations as a clip on its skeleton.
    ///
    /// Channels on nodes outside the skeleton, other than its ancestors, and
    /// morph weight channels do not move joints and are left out. A channel
    /// on a node above the skeleton is an error, because the skeleton folds
    /// those nodes into its rest pose.
    pub fn clip(&self, name: &str, skeleton: &Skeleton) -> Result<Clip> {
        let animation = self
            .animations
            .iter()
            .find(|animation| animation.name == name)
            .ok_or_else(|| {
                let names = self.clip_names();
                ModelError::invalid(if names.is_empty() {
                    format!("No clip is named {name:?}; the model has no animations")
                } else {
                    format!("No clip is named {name:?}. Clips: {}", names.join(", "))
                })
            })?;
        let joints: BTreeSet<usize> = self.joint_nodes().into_iter().collect();
        let above: BTreeSet<usize> = joints
            .iter()
            .flat_map(|&joint| {
                std::iter::successors(self.nodes[joint].parent, |&node| self.nodes[node].parent)
            })
            .filter(|node| !joints.contains(node))
            .collect();
        let rest = self.rest_nodes();
        let mut tracks: BTreeMap<String, TransformTrack> = BTreeMap::new();
        for channel in &animation.channels {
            let node = &self.nodes[channel.node];
            if channel.property == Property::Weights {
                continue;
            }
            if above.contains(&channel.node) {
                return Err(ModelError::invalid(format!(
                    "Clip {name} animates {}, above the skeleton's root joints; only joints can be animated",
                    node.name
                )));
            }
            if !joints.contains(&channel.node) {
                continue;
            }
            // A root joint's curve is relative to the nodes above it, which the skeleton folds in.
            let base = match node.parent {
                None => Mat4::IDENTITY,
                Some(parent) => match self.joint_ancestor(channel.node, &joints) {
                    Some(ancestor) => rest[ancestor].inverse() * rest[parent],
                    None => rest[parent],
                },
            };
            let track = tracks.entry(node.name.clone()).or_default();
            let (times, values, interpolation) = keys(channel);
            match channel.property {
                Property::Translation => {
                    let values = values
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|v| base.transform_point3(Vec3::from_slice(v)))
                        .collect();
                    track.translation = Some(curve(times, values, interpolation));
                }
                Property::Rotation => {
                    let turn = Transform::from_matrix(base).rotation;
                    let values = values
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|v| (turn * Quat::from_slice(v)).normalize())
                        .collect();
                    track.rotation = Some(curve(times, values, interpolation));
                }
                Property::Scale => {
                    let scale = Transform::from_matrix(base).scale;
                    let values = values
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .map(|v| scale * Vec3::from_slice(v))
                        .collect();
                    track.scale = Some(curve(times, values, interpolation));
                }
                Property::Weights => {}
            }
        }
        let clip = Clip {
            name: name.to_owned(),
            duration: animation.duration(),
            joints: tracks,
            root_motion: None,
            attachments: Vec::new(),
        };
        clip.validate(skeleton)
            .map_err(|error| ModelError::invalid(ErrorChain(&error).to_string()))?;
        Ok(clip)
    }
}

fn curve<T>(times: Vec<f32>, values: Vec<T>, interpolation: Interpolation) -> Curve<T> {
    Curve {
        times,
        values,
        interpolation,
    }
}

/// A channel's keys as linear or step keys, resampling a cubic spline.
fn keys(channel: &load::Channel) -> (Vec<f32>, Vec<f32>, Interpolation) {
    match channel.interpolation {
        load::Interpolation::Linear => (
            channel.times.clone(),
            channel.values.clone(),
            Interpolation::Linear,
        ),
        load::Interpolation::Step => (
            channel.times.clone(),
            channel.values.clone(),
            Interpolation::Step,
        ),
        load::Interpolation::CubicSpline => {
            let width = channel.values.len() / channel.times.len().max(1) / 3;
            let (Some(&first), Some(&last)) = (channel.times.first(), channel.times.last()) else {
                return (Vec::new(), Vec::new(), Interpolation::Linear);
            };
            let steps = ((last - first) * CUBIC_SAMPLES_PER_SECOND).ceil().max(1.) as usize;
            let mut times = Vec::with_capacity(steps + 1);
            let mut values = Vec::with_capacity((steps + 1) * width);
            for step in 0..=steps {
                let time = first + (last - first) * step as f32 / steps as f32;
                times.push(time);
                let mut value = load::sample_cubic(channel, time, width);
                if channel.property == Property::Rotation {
                    let normal = Quat::from_slice(&value).normalize();
                    value = normal.to_array().to_vec();
                }
                values.extend(value);
            }
            (times, values, Interpolation::Linear)
        }
    }
}

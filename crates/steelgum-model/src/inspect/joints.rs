//! The skeleton section of an inspection.

use std::collections::BTreeMap;

use glam::{Mat4, Vec3};
use serde::Serialize;
use steelgum::animation::Skeleton;

use crate::load::Model;
use crate::math::{round, rounded};
use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

/// A flat rig's estimated tail must lie within this angle of the joint's bind +Y axis.
const TAIL_CONE_DEGREES: f32 = 20.;

pub const FLAT_RIG_WARNING: &str = "no hierarchy: local-space clips will not retarget. Every joint is a root, so a clip's joint rotations do not carry to the joints below. Rebuild the asset's skeleton from a hierarchical one with steelgum_rebuild_skeleton";
const ESTIMATED_TAILS: &str = "Tails and lengths are estimated: each joint's tail is the nearest joint ahead along its bind +Y axis, within 20 degrees. Joints with none, such as fingertips, have no tail";

#[derive(Debug, Serialize)]
pub struct SkeletonReport {
    pub joint_count: usize,
    pub roots: Vec<String>,
    /// Problems with the skeleton that do not stop it posing.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub joints: Vec<JointReport>,
}

/// One joint, with its rest transform relative to its parent and in model space.
#[derive(Debug, Serialize)]
pub struct JointReport {
    pub name: String,
    pub parent: Option<String>,
    pub children: Vec<String>,
    pub depth: usize,
    pub local: LocalReport,
    /// Model-space position of the joint's origin.
    pub head: [f64; 3],
    /// Model-space rotation, quaternion `[x, y, z, w]`.
    pub rotation: [f64; 4],
    /// The mean of the child joints' heads; absent on a leaf joint. On a
    /// flat rig, estimated from the joints ahead along the bind +Y axis.
    pub tail: Option<[f64; 3]>,
    /// Head to tail in metres; absent on a leaf joint.
    pub length: Option<f64>,
    /// The tail is estimated, because the rig has no hierarchy.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tail_estimated: bool,
    /// Vertices this joint weighs most on, across every skinned mesh.
    pub weighted_vertices: usize,
}

#[derive(Debug, Serialize)]
pub struct LocalReport {
    pub translation: [f64; 3],
    pub rotation: [f64; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<[f64; 3]>,
}

/// Report the skeleton, or only `only` and the joints below it.
pub fn report(
    model: &Model,
    skeleton: Option<&Skeleton>,
    only: Option<&str>,
) -> Result<SkeletonReport> {
    let Some(skeleton) = skeleton else {
        if let Some(name) = only {
            return Err(ModelError::invalid(format!(
                "The model has no skin, so no joint named {name:?}"
            )));
        }
        return Ok(SkeletonReport {
            joint_count: 0,
            roots: Vec::new(),
            warnings: Vec::new(),
            joints: Vec::new(),
        });
    };
    let joints = skeleton.joints();
    let world = skeleton.world(&skeleton.rest_pose());
    let flat = joints.len() > 1 && joints.iter().all(|joint| joint.parent.is_none());
    let weighted = weighted_vertices(model);
    let children = |index: usize| -> Vec<usize> {
        (index + 1..joints.len())
            .filter(|&child| joints[child].parent == Some(index))
            .collect()
    };
    let depth = |mut index: usize| {
        let mut depth = 0;
        while let Some(parent) = joints[index].parent {
            depth += 1;
            index = parent;
        }
        depth
    };
    let shown: Vec<usize> = match only {
        Some(name) => {
            let root = skeleton
                .require(name)
                .map_err(|error| ModelError::invalid(ErrorChain(&error).to_string()))?;
            // Parents come first, so one pass finds every descendant.
            let mut inside = vec![false; joints.len()];
            inside[root] = true;
            for index in root + 1..joints.len() {
                inside[index] = joints[index].parent.is_some_and(|parent| inside[parent]);
            }
            (0..joints.len()).filter(|&index| inside[index]).collect()
        }
        None => (0..joints.len()).collect(),
    };
    let reports = shown
        .into_iter()
        .map(|index| {
            let joint = &joints[index];
            let below = children(index);
            let (_, rotation, head) = world[index].to_scale_rotation_translation();
            let tail = if flat {
                estimated_tail(&world, index)
            } else {
                (!below.is_empty()).then(|| {
                    below
                        .iter()
                        .map(|&child| head_of(&world[child]))
                        .sum::<Vec3>()
                        / below.len() as f32
                })
            };
            let unit_scale = (joint.rest.scale - Vec3::ONE).abs().max_element() < 1e-5;
            JointReport {
                name: joint.name.clone(),
                parent: joint.parent.map(|parent| joints[parent].name.clone()),
                children: below
                    .iter()
                    .map(|&child| joints[child].name.clone())
                    .collect(),
                depth: depth(index),
                local: LocalReport {
                    translation: rounded(joint.rest.translation),
                    rotation: joint.rest.rotation.to_array().map(round),
                    scale: (!unit_scale).then(|| rounded(joint.rest.scale)),
                },
                head: rounded(head),
                rotation: rotation.to_array().map(round),
                tail: tail.map(rounded),
                length: tail.map(|tail| round(tail.distance(head))),
                tail_estimated: flat && tail.is_some(),
                weighted_vertices: weighted.get(&joint.name).copied().unwrap_or(0),
            }
        })
        .collect();
    Ok(SkeletonReport {
        joint_count: joints.len(),
        roots: joints
            .iter()
            .filter(|joint| joint.parent.is_none())
            .map(|joint| joint.name.clone())
            .collect(),
        warnings: if flat {
            vec![FLAT_RIG_WARNING.to_owned(), ESTIMATED_TAILS.to_owned()]
        } else {
            Vec::new()
        },
        joints: reports,
    })
}

/// On a flat rig, the head of the nearest joint ahead along `index`'s bind
/// +Y axis, where glTF exporters point bones, within [`TAIL_CONE_DEGREES`].
fn estimated_tail(world: &[Mat4], index: usize) -> Option<Vec3> {
    let head = head_of(&world[index]);
    let axis = world[index].transform_vector3(Vec3::Y).try_normalize()?;
    let cone = TAIL_CONE_DEGREES.to_radians().cos();
    world
        .iter()
        .enumerate()
        .filter(|&(other, _)| other != index)
        .map(|(_, matrix)| head_of(matrix))
        .filter_map(|other| {
            let offset = other - head;
            let along = offset.dot(axis);
            (along > 1e-5 && along >= offset.length() * cone).then_some((along, other))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, other)| other)
}

fn head_of(matrix: &Mat4) -> Vec3 {
    matrix.w_axis.truncate()
}

/// How many vertices each joint name dominates, across every skinned mesh.
fn weighted_vertices(model: &Model) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for node in &model.nodes {
        let (Some(mesh), Some(skin)) = (node.mesh, node.skin) else {
            continue;
        };
        let joints = &model.skins[skin].joints;
        for primitive in &model.meshes[mesh].primitives {
            let (Some(sets), Some(weights)) = (&primitive.joints, &primitive.weights) else {
                continue;
            };
            for (set, weight) in sets.iter().zip(weights) {
                let heaviest = (0..4).max_by(|&a, &b| weight[a].total_cmp(&weight[b]));
                if let Some(slot) = heaviest
                    && weight[slot] > 0.
                    && let Some(&node) = joints.get(set[slot] as usize)
                {
                    *counts.entry(model.nodes[node].name.clone()).or_default() += 1;
                }
            }
        }
    }
    counts
}

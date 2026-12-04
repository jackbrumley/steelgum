//! Rebuild a skinned asset's joint hierarchy from a reference skeleton.
//!
//! An exporter may write every joint of a rig as a root, with its bind pose
//! in model space. The mesh skins correctly at rest, but a local-space clip
//! cannot drive it: a joint's rotation never reaches the joints below it.
//! Rebuilding a skeleton matches the asset's joints to a reference skeleton by name and
//! rebuilds the hierarchy with the reference's rest transforms. The mesh,
//! weights and materials stay as they are, and new inverse bind matrices
//! keep the bind pose exactly where it was.
//!
//! The reference may face another way or stand elsewhere, such as a source
//! rig a half turn from its game export. The rigid motion that best lays the
//! reference's joints onto the asset's is fitted and kept on a node above
//! the new root joints, so clip curves on the root joints still compose with it.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Mat4, Quat, Vec3};
use serde::Serialize;
use serde_json::{Map, Value, json};
use steelgum::animation::{Skeleton, Transform};

use crate::glb::Glb;
use crate::load::Model;
use crate::math::{round, rounded};
use crate::skinning;
use crate::{ModelError, Result};

/// A rebuilt file whose rest vertices move more than this, in metres, is not written.
pub const MAX_BIND_ERROR: f32 = 1e-4;
/// Below these the alignment is the identity, and no node is added for it.
const SAME_ROTATION: f32 = 1e-5;
const SAME_PLACE: f32 = 1e-6;
/// Metres along each joint axis at which the alignment compares orientations.
const AXIS_PROBE: f32 = 0.05;
/// The node above the new root joints that holds the alignment.
pub const ALIGNMENT_NODE: &str = "SkeletonAlignment";

/// The new file and what was done to make it.
pub struct SkeletonRebuild {
    pub glb: Vec<u8>,
    pub report: SkeletonRebuildReport,
}

#[derive(Clone, Debug, Serialize)]
pub struct SkeletonRebuildReport {
    /// Root joints before and after.
    pub roots_before: usize,
    pub roots_after: usize,
    /// Asset joints found in the reference by name.
    pub matched: Vec<String>,
    /// Asset joints the reference lacks; they stay roots where they were.
    pub unmatched: Vec<String>,
    /// Reference joints the asset lacks; added as plain nodes to keep the chains whole.
    pub reference_only: Vec<String>,
    pub alignment: Alignment,
    /// How far the aligned reference joints are from the asset's own.
    /// Inverse binds absorb the difference, so it does not move the mesh.
    pub joint_fit: JointFit,
    /// The largest rest-pose vertex movement, rebuilt against the original, in metres.
    pub bind_pose_error: f64,
}

/// The rigid motion from the reference skeleton's space to the asset's.
#[derive(Clone, Debug, Serialize)]
pub struct Alignment {
    /// Quaternion `[x, y, z, w]`.
    pub rotation: [f64; 4],
    pub rotation_degrees: f64,
    pub translation: [f64; 3],
    /// The node that holds it, when it is not the identity.
    pub node: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct JointFit {
    pub max_position_error: f64,
    pub mean_position_error: f64,
    pub max_rotation_degrees: f64,
    /// The joint with the largest position error.
    pub worst_joint: Option<String>,
}

/// Rebuild a GLB's skeleton on `reference`'s skeleton by joint name.
pub fn rebuild_skeleton(asset: &[u8], reference: &Model) -> Result<SkeletonRebuild> {
    let mut glb = Glb::parse(asset)?;
    let model = Model::from_slice(asset, std::path::Path::new("."))?;
    let skeleton = reference.skeleton()?;
    let joints: BTreeSet<usize> = model.joint_nodes().into_iter().collect();
    if joints.is_empty() {
        return Err(ModelError::invalid(
            "The asset has no skin, so no skeleton to rebuild",
        ));
    }
    refuse_joint_animations(&model, &joints)?;
    let by_name = joint_names(&model, &joints)?;
    let old_world = model.rest_nodes();
    let reference_world = skeleton.world(&skeleton.rest_pose());

    let matched: Vec<(usize, usize)> = skeleton
        .joints()
        .iter()
        .enumerate()
        .filter_map(|(index, joint)| Some((index, *by_name.get(joint.name.as_str())?)))
        .collect();
    if matched.len() < 3 {
        return Err(ModelError::invalid(format!(
            "Only {} of the asset's joints match the reference by name; rebuilding the skeleton needs at least 3",
            matched.len()
        )));
    }
    // Each joint's head and a point along each of its axes, so the joints'
    // orientations settle a turn that their heads alone leave open, as on a
    // straight chain.
    let points: Vec<(Vec3, Vec3, f32)> = matched
        .iter()
        .flat_map(|&(reference, node)| {
            [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z].map(|axis| {
                let probe = axis * AXIS_PROBE;
                (
                    reference_world[reference].transform_point3(probe),
                    old_world[node].transform_point3(probe),
                    1.,
                )
            })
        })
        .collect();
    let alignment = crate::fit::rigid(&points);
    let joint_fit = joint_fit(&reference_world, &old_world, &model, &matched, alignment);

    let (_, turn, shift) = alignment.to_scale_rotation_translation();
    let identity =
        turn.angle_between(Quat::IDENTITY) < SAME_ROTATION && shift.length() < SAME_PLACE;
    let wrapper = rebuild_nodes(
        &mut glb.document,
        &model,
        &skeleton,
        &matched,
        &joints,
        &old_world,
        (!identity).then_some(alignment),
    )?;

    // Inverse binds from the new hierarchy, so each joint's rest skinning matrix is unchanged.
    let staged = Model::from_slice(&glb.to_bytes()?, std::path::Path::new("."))?;
    let new_world = staged.rest_nodes();
    for (skin_index, skin) in model.skins.iter().enumerate() {
        let matrices: Vec<f32> = skin
            .joints
            .iter()
            .zip(&skin.inverse_bind)
            .flat_map(|(&node, inverse)| {
                (new_world[node].inverse() * old_world[node] * *inverse).to_cols_array()
            })
            .collect();
        write_inverse_binds(&mut glb, skin_index, &matrices)?;
    }
    let bytes = glb.to_bytes()?;
    let rebuilt = Model::from_slice(&bytes, std::path::Path::new("."))?;
    let bind_pose_error = bind_pose_error(&model, &rebuilt)?;

    let unmatched: Vec<String> = by_name
        .iter()
        .filter(|(name, _)| skeleton.joint(name).is_none())
        .map(|(name, _)| (*name).to_owned())
        .collect();
    let reference_only = skeleton
        .joints()
        .iter()
        .filter(|joint| !by_name.contains_key(joint.name.as_str()))
        .map(|joint| joint.name.clone())
        .collect();
    let roots = |model: &Model| -> Result<usize> {
        Ok(model
            .skeleton()?
            .joints()
            .iter()
            .filter(|joint| joint.parent.is_none())
            .count())
    };
    Ok(SkeletonRebuild {
        report: SkeletonRebuildReport {
            roots_before: roots(&model)?,
            roots_after: roots(&rebuilt)?,
            matched: matched
                .iter()
                .map(|&(reference, _)| skeleton.joints()[reference].name.clone())
                .collect(),
            unmatched,
            reference_only,
            alignment: Alignment {
                rotation: turn.to_array().map(round),
                rotation_degrees: round(turn.angle_between(Quat::IDENTITY).to_degrees()),
                translation: rounded(shift),
                node: wrapper.then(|| ALIGNMENT_NODE.to_owned()),
            },
            joint_fit,
            // A tenth of a micrometre: the error is usually far below the other reports' rounding.
            bind_pose_error: (f64::from(bind_pose_error) * 1e7).round() / 1e7,
        },
        glb: bytes,
    })
}

/// Clip curves on the old joints are relative to the old parents, so they would be wrong.
fn refuse_joint_animations(model: &Model, joints: &BTreeSet<usize>) -> Result<()> {
    let animated: BTreeSet<&str> = model
        .animations
        .iter()
        .filter(|animation| {
            animation
                .channels
                .iter()
                .any(|channel| joints.contains(&channel.node))
        })
        .map(|animation| animation.name.as_str())
        .collect();
    if animated.is_empty() {
        return Ok(());
    }
    Err(ModelError::invalid(format!(
        "The asset's clips {} animate its joints, and their curves are relative to the old hierarchy; remove them before rebuilding the skeleton",
        animated.into_iter().collect::<Vec<_>>().join(", ")
    )))
}

/// Joint nodes by name, refusing duplicate names, which cannot be matched.
fn joint_names<'m>(model: &'m Model, joints: &BTreeSet<usize>) -> Result<BTreeMap<&'m str, usize>> {
    let mut by_name = BTreeMap::new();
    for &node in joints {
        let name = model.nodes[node].name.as_str();
        if by_name.insert(name, node).is_some() {
            return Err(ModelError::invalid(format!(
                "Two of the asset's joints are named {name:?}; joints are matched by name"
            )));
        }
    }
    Ok(by_name)
}

fn joint_fit(
    reference_world: &[Mat4],
    old_world: &[Mat4],
    model: &Model,
    matched: &[(usize, usize)],
    alignment: Mat4,
) -> JointFit {
    let mut worst: Option<(f32, usize)> = None;
    let (mut total, mut turn) = (0., 0f32);
    for &(reference, node) in matched {
        let aligned = alignment * reference_world[reference];
        let error = aligned
            .w_axis
            .truncate()
            .distance(old_world[node].w_axis.truncate());
        total += error;
        if worst.is_none_or(|(largest, _)| error > largest) {
            worst = Some((error, node));
        }
        let (_, ours, _) = old_world[node].to_scale_rotation_translation();
        let (_, theirs, _) = aligned.to_scale_rotation_translation();
        turn = turn.max(ours.angle_between(theirs).to_degrees());
    }
    JointFit {
        max_position_error: worst.map_or(0., |(error, _)| round(error)),
        mean_position_error: round(total / matched.len().max(1) as f32),
        max_rotation_degrees: round(turn),
        worst_joint: worst.map(|(_, node)| model.nodes[node].name.clone()),
    }
}

/// Rewrite the document's nodes into the reference hierarchy. Returns whether
/// an alignment node was added.
fn rebuild_nodes(
    document: &mut Value,
    model: &Model,
    skeleton: &Skeleton,
    matched: &[(usize, usize)],
    joints: &BTreeSet<usize>,
    old_world: &[Mat4],
    alignment: Option<Mat4>,
) -> Result<bool> {
    let nodes = document["nodes"]
        .as_array_mut()
        .ok_or_else(|| ModelError::invalid("the GLB has no nodes"))?;
    // Detach every joint from its old parent; the reference decides parents now.
    for node in nodes.iter_mut() {
        if let Some(children) = node.get_mut("children").and_then(Value::as_array_mut) {
            children.retain(|child| {
                child
                    .as_u64()
                    .is_none_or(|child| !joints.contains(&(child as usize)))
            });
            if children.is_empty() {
                node.as_object_mut().map(|node| node.remove("children"));
            }
        }
    }
    let mut node_of: Vec<usize> = Vec::with_capacity(skeleton.joints().len());
    let placed: BTreeMap<usize, usize> = matched.iter().copied().collect();
    for (index, joint) in skeleton.joints().iter().enumerate() {
        let node = match placed.get(&index) {
            Some(&node) => node,
            None => {
                nodes.push(json!({"name": joint.name}));
                nodes.len() - 1
            }
        };
        set_transform(&mut nodes[node], joint.rest.matrix())?;
        if let Some(parent) = joint.parent {
            push_child(&mut nodes[node_of[parent]], node)?;
        }
        node_of.push(node);
    }
    let roots: Vec<usize> = skeleton
        .joints()
        .iter()
        .zip(&node_of)
        .filter(|(joint, _)| joint.parent.is_none())
        .map(|(_, &node)| node)
        .collect();
    let top: Vec<usize> = match alignment {
        Some(alignment) => {
            nodes.push(json!({"name": ALIGNMENT_NODE, "children": roots}));
            let node = nodes.len() - 1;
            set_transform(&mut nodes[node], alignment)?;
            vec![node]
        }
        None => roots,
    };
    // Joints the reference lacks keep their place, as roots.
    let unmatched: Vec<usize> = joints
        .iter()
        .copied()
        .filter(|node| !matched.iter().any(|&(_, placed)| placed == *node))
        .collect();
    for &node in &unmatched {
        set_transform(&mut nodes[node], old_world[node])?;
    }
    // Other children of joints, such as a rigid attachment, keep their rest place.
    let new_world = world_of(nodes)?;
    for &joint in joints {
        for &child in &model.nodes[joint].children {
            if joints.contains(&child) {
                continue;
            }
            let local = new_world[joint].inverse() * old_world[child];
            set_transform(&mut nodes[child], local)?;
        }
    }
    let scenes = document["scenes"].as_array_mut();
    let mut added = false;
    for scene in scenes.into_iter().flatten() {
        let Some(list) = scene.get_mut("nodes").and_then(Value::as_array_mut) else {
            continue;
        };
        list.retain(|node| {
            node.as_u64()
                .is_none_or(|node| !joints.contains(&(node as usize)))
        });
        list.extend(top.iter().chain(&unmatched).map(|&node| json!(node)));
        added = true;
    }
    if !added {
        document["scenes"] = json!([{"nodes": top.iter().chain(&unmatched).collect::<Vec<_>>()}]);
        document["scene"] = json!(0);
    }
    for skin in document["skins"].as_array_mut().into_iter().flatten() {
        // The old skeleton root may no longer be the joints' common root.
        skin.as_object_mut().map(|skin| skin.remove("skeleton"));
    }
    Ok(alignment.is_some())
}

/// Every node's model-space matrix from the document's TRS values.
fn world_of(nodes: &[Value]) -> Result<Vec<Mat4>> {
    let local: Vec<Mat4> = nodes.iter().map(local_of).collect();
    let mut parent = vec![None; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        for child in node["children"].as_array().into_iter().flatten() {
            let child = child
                .as_u64()
                .ok_or_else(|| ModelError::invalid("a node child is not an index"))?
                as usize;
            *parent
                .get_mut(child)
                .ok_or_else(|| ModelError::invalid("a node child is out of range"))? = Some(index);
        }
    }
    Ok((0..nodes.len())
        .map(|mut index| {
            let mut world = local[index];
            while let Some(above) = parent[index] {
                world = local[above] * world;
                index = above;
            }
            world
        })
        .collect())
}

fn local_of(node: &Value) -> Mat4 {
    let floats = |key: &str| -> Option<Vec<f32>> {
        node.get(key)?
            .as_array()?
            .iter()
            .map(|value| value.as_f64().map(|value| value as f32))
            .collect()
    };
    if let Some(matrix) = floats("matrix").filter(|matrix| matrix.len() == 16) {
        return Mat4::from_cols_slice(&matrix);
    }
    let translation = floats("translation").map_or(Vec3::ZERO, |v| Vec3::from_slice(&v));
    let rotation = floats("rotation").map_or(Quat::IDENTITY, |v| Quat::from_slice(&v).normalize());
    let scale = floats("scale").map_or(Vec3::ONE, |v| Vec3::from_slice(&v));
    Mat4::from_scale_rotation_translation(scale, rotation, translation)
}

/// A glTF node as a JSON object, or an error naming the malformed node.
fn node_object(node: &mut Value) -> Result<&mut Map<String, Value>> {
    node.as_object_mut()
        .ok_or_else(|| ModelError::invalid("a glTF node is not a JSON object"))
}

pub(crate) fn set_transform(node: &mut Value, matrix: Mat4) -> Result<()> {
    let transform = Transform::from_matrix(matrix);
    let object = node_object(node)?;
    object.remove("matrix");
    object.insert(
        "translation".into(),
        json!(transform.translation.to_array()),
    );
    object.insert(
        "rotation".into(),
        json!(transform.rotation.normalize().to_array()),
    );
    object.insert("scale".into(), json!(transform.scale.to_array()));
    Ok(())
}

fn push_child(node: &mut Value, child: usize) -> Result<()> {
    node_object(node)?
        .entry("children")
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| ModelError::invalid("a glTF node's children is not an array"))?
        .push(json!(child));
    Ok(())
}

/// Store a skin's inverse bind matrices in a new accessor at the end of the binary chunk.
pub(crate) fn write_inverse_binds(glb: &mut Glb, skin: usize, matrices: &[f32]) -> Result<()> {
    let buffer = &glb.document["buffers"][0];
    if buffer.is_null() || buffer.get("uri").is_some() {
        return Err(ModelError::invalid(
            "the GLB's first buffer is not its binary chunk; rebuilding the skeleton writes into that chunk",
        ));
    }
    let bytes: Vec<u8> = matrices
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let offset = glb.append(&bytes);
    let document = &mut glb.document;
    document["buffers"][0]["byteLength"] = json!(glb.binary.len());
    let views = document["bufferViews"]
        .as_array_mut()
        .ok_or_else(|| ModelError::invalid("the GLB has no buffer views"))?;
    views.push(json!({"buffer": 0, "byteOffset": offset, "byteLength": bytes.len()}));
    let view = views.len() - 1;
    let accessors = document["accessors"]
        .as_array_mut()
        .ok_or_else(|| ModelError::invalid("the GLB has no accessors"))?;
    accessors.push(json!({
        "bufferView": view, "componentType": 5126, "count": matrices.len() / 16, "type": "MAT4",
    }));
    document["skins"][skin]["inverseBindMatrices"] = json!(accessors.len() - 1);
    Ok(())
}

/// The largest distance a rest-pose vertex moved between `before` and `after`.
fn bind_pose_error(before: &Model, after: &Model) -> Result<f32> {
    let (before, after) = (skinning::rest(before)?, skinning::rest(after)?);
    let mut worst = 0f32;
    for (old, new) in before.iter().zip(&after) {
        for (a, b) in old.positions.iter().zip(&new.positions) {
            worst = worst.max(a.distance(*b));
        }
    }
    Ok(worst)
}

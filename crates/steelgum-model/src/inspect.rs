//! What a model asset contains: meshes, materials, bounds, the skeleton,
//! skins, animation clips and morph targets, for `steelgum_inspect_asset`.

use std::collections::BTreeSet;

use glam::Vec3;
use serde::Serialize;
use steelgum::animation::Skeleton;

use crate::Result;
use crate::load::Model;
use crate::math::{Aabb, round};
use crate::skinning::skin;

mod joints;

pub use joints::{JointReport, LocalReport, SkeletonReport};

/// Filters that keep a large report short.
#[derive(Clone, Debug, Default)]
pub struct InspectOptions {
    /// Report only the skeleton.
    pub joints_only: bool,
    /// Report only this joint and the joints below it.
    pub joint: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    /// Overall model-space bounds in the rest pose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<Aabb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meshes: Option<Vec<MeshReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub materials: Option<Vec<MaterialReport>>,
    pub skeleton: SkeletonReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skins: Option<Vec<SkinReport>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animations: Option<Vec<AnimationReport>>,
}

/// One node that draws a mesh.
#[derive(Debug, Serialize)]
pub struct MeshReport {
    pub name: String,
    pub node: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin: Option<String>,
    pub vertices: usize,
    pub triangles: usize,
    /// Model-space bounds in the rest pose.
    pub bounds: Aabb,
    pub primitives: Vec<PrimitiveReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub morph_targets: Option<MorphReport>,
}

#[derive(Debug, Serialize)]
pub struct PrimitiveReport {
    pub material: Option<String>,
    pub mode: &'static str,
    pub vertices: usize,
    pub triangles: usize,
    pub attributes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MorphReport {
    pub count: usize,
    pub names: Vec<String>,
    pub default_weights: Vec<f32>,
}

#[derive(Debug, Serialize)]
pub struct MaterialReport {
    pub name: String,
    pub base_color: [f64; 4],
    pub metallic: f64,
    pub roughness: f64,
    pub textures: Vec<&'static str>,
    pub alpha_mode: &'static str,
    pub double_sided: bool,
}

#[derive(Debug, Serialize)]
pub struct SkinReport {
    pub name: String,
    pub skeleton: Option<String>,
    pub joint_count: usize,
    /// Joint names in `JOINTS_0` order.
    pub joints: Vec<String>,
    /// Joints no vertex of this skin's meshes is weighted to.
    pub unweighted_joints: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct AnimationReport {
    pub name: String,
    pub duration: f64,
    pub channels: usize,
    /// Bones and other nodes the clip moves.
    pub targets: Vec<String>,
    pub properties: Vec<&'static str>,
}

/// Report what `model` contains, filtered by `options`.
pub fn inspect(model: &Model, options: &InspectOptions) -> Result<Inspection> {
    let rig = if model.joint_nodes().is_empty() {
        None
    } else {
        Some(model.skeleton()?)
    };
    let skeleton = joints::report(model, rig.as_ref(), options.joint.as_deref())?;
    if options.joints_only || options.joint.is_some() {
        return Ok(Inspection {
            bounds: None,
            meshes: None,
            materials: None,
            skeleton,
            skins: None,
            animations: None,
        });
    }
    let parts = rest_positions(model, rig.as_ref())?;
    let meshes = mesh_reports(model, &parts);
    let bounds = meshes
        .iter()
        .fold(Aabb::EMPTY, |bounds, mesh| bounds.union(mesh.bounds));
    Ok(Inspection {
        bounds: Some(bounds),
        meshes: Some(meshes),
        materials: Some(
            model
                .materials
                .iter()
                .map(|material| MaterialReport {
                    name: material.name.clone(),
                    base_color: material.base_color.map(round),
                    metallic: round(material.metallic),
                    roughness: round(material.roughness),
                    textures: material.textures.clone(),
                    alpha_mode: material.alpha_mode,
                    double_sided: material.double_sided,
                })
                .collect(),
        ),
        skeleton,
        skins: Some(skin_reports(model)),
        animations: Some(
            model
                .animations
                .iter()
                .map(|animation| {
                    let targets: BTreeSet<&str> = animation
                        .channels
                        .iter()
                        .map(|channel| model.nodes[channel.node].name.as_str())
                        .collect();
                    let properties: BTreeSet<&'static str> = animation
                        .channels
                        .iter()
                        .map(|channel| channel.property.name())
                        .collect();
                    AnimationReport {
                        name: animation.name.clone(),
                        duration: round(animation.duration()),
                        channels: animation.channels.len(),
                        targets: targets.into_iter().map(str::to_owned).collect(),
                        properties: properties.into_iter().collect(),
                    }
                })
                .collect(),
        ),
    })
}

/// Rest-pose positions of every primitive, in the order `skin` lists them.
fn rest_positions(model: &Model, rig: Option<&Skeleton>) -> Result<Vec<Vec<Vec3>>> {
    let rest = model.rest_nodes();
    let instances = model.nodes.iter().filter(|node| node.mesh.is_some());
    if instances.clone().next().is_none() {
        return Ok(Vec::new());
    }
    let triangles = instances
        .clone()
        .flat_map(|node| &model.meshes[node.mesh.unwrap_or_default()].primitives)
        .all(|primitive| primitive.mode == "triangles");
    if let (true, Some(rig)) = (triangles, rig) {
        let world = rig.world(&rig.rest_pose());
        return Ok(skin(model, rig, &world)?
            .into_iter()
            .map(|part| part.positions)
            .collect());
    }
    // Without a skin, or with points and lines, place every primitive by its node.
    let mut parts = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let Some(mesh) = node.mesh else { continue };
        for primitive in &model.meshes[mesh].primitives {
            parts.push(
                primitive
                    .positions
                    .iter()
                    .map(|point| rest[index].transform_point3(*point))
                    .collect(),
            );
        }
    }
    Ok(parts)
}

fn mesh_reports(model: &Model, parts: &[Vec<Vec3>]) -> Vec<MeshReport> {
    let mut next = 0;
    let mut reports = Vec::new();
    for node in &model.nodes {
        let Some(mesh_index) = node.mesh else {
            continue;
        };
        let mesh = &model.meshes[mesh_index];
        let mut bounds = Aabb::EMPTY;
        let primitives = mesh
            .primitives
            .iter()
            .map(|primitive| {
                bounds = bounds.union(Aabb::of(parts[next].iter().copied()));
                next += 1;
                PrimitiveReport {
                    material: primitive
                        .material
                        .map(|material| model.materials[material].name.clone()),
                    mode: primitive.mode,
                    vertices: primitive.positions.len(),
                    triangles: if primitive.mode == "triangles" {
                        primitive.indices.len() / 3
                    } else {
                        0
                    },
                    attributes: primitive.attributes.clone(),
                }
            })
            .collect::<Vec<_>>();
        let target_count = mesh
            .primitives
            .iter()
            .map(|primitive| primitive.targets.len())
            .max()
            .unwrap_or(0);
        reports.push(MeshReport {
            name: mesh.name.clone(),
            node: node.name.clone(),
            skin: node.skin.map(|skin| model.skins[skin].name.clone()),
            vertices: primitives.iter().map(|primitive| primitive.vertices).sum(),
            triangles: primitives.iter().map(|primitive| primitive.triangles).sum(),
            bounds,
            primitives,
            morph_targets: (target_count > 0).then(|| MorphReport {
                count: target_count,
                names: mesh.target_names.clone(),
                default_weights: mesh.weights.clone(),
            }),
        });
    }
    reports
}

fn skin_reports(model: &Model) -> Vec<SkinReport> {
    // Count weights per skin, not per node, so a joint shared by two skins is judged per skin.
    model
        .skins
        .iter()
        .enumerate()
        .map(|(skin_index, skin)| {
            let mut used = vec![false; skin.joints.len()];
            for node in &model.nodes {
                let (Some(mesh), Some(node_skin)) = (node.mesh, node.skin) else {
                    continue;
                };
                if node_skin != skin_index {
                    continue;
                }
                for primitive in &model.meshes[mesh].primitives {
                    let (Some(sets), Some(weights)) = (&primitive.joints, &primitive.weights)
                    else {
                        continue;
                    };
                    for (set, weight) in sets.iter().zip(weights) {
                        for slot in 0..4 {
                            if weight[slot] > 0.
                                && let Some(flag) = used.get_mut(set[slot] as usize)
                            {
                                *flag = true;
                            }
                        }
                    }
                }
            }
            SkinReport {
                name: skin.name.clone(),
                skeleton: skin.skeleton.map(|node| model.nodes[node].name.clone()),
                joint_count: skin.joints.len(),
                joints: skin
                    .joints
                    .iter()
                    .map(|&joint| model.nodes[joint].name.clone())
                    .collect(),
                unweighted_joints: skin
                    .joints
                    .iter()
                    .zip(&used)
                    .filter(|(_, used)| !**used)
                    .map(|(&joint, _)| model.nodes[joint].name.clone())
                    .collect(),
            }
        })
        .collect()
}

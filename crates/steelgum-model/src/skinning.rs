//! Skin a model's meshes on the CPU with a posed skeleton.
//!
//! Every skinned asset binds to the skeleton by joint name, using its own
//! inverse bind matrices, so several assets made on one skeleton share one
//! pose. A mesh without a skin follows the nearest joint above it in its own
//! file, or stays where the file places it.

use std::collections::BTreeSet;

use glam::{Mat4, Vec3};
use steelgum::animation::{Skeleton, skinning_matrices};
use steelgum::rendering::material::PbrMaterial;
use steelgum::rendering::model::MeshPart;

use crate::Material;
use crate::load::Model;
use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

/// One posed primitive, ready to draw or measure.
#[derive(Clone, Debug)]
pub struct PosedPart {
    /// `mesh/primitive`, for reports.
    pub label: String,
    pub material: String,
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    /// Linear RGBA: material colour times vertex colour.
    pub colors: Vec<[f32; 4]>,
    /// Every UV set of the primitive, unchanged by posing.
    pub uvs: Vec<Vec<[f32; 2]>>,
    /// Posed tangents with the bitangent sign in `w`, when the primitive has them.
    pub tangents: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u32>,
    /// The material with its textures. Its base colour is white because
    /// `colors` already carries the material colour.
    pub surface: PbrMaterial,
    /// Joint names a vertex can be dominated by.
    pub joint_names: Vec<String>,
    /// Each vertex's heaviest joint, as an index into `joint_names`.
    pub dominant: Vec<Option<u16>>,
}

impl PosedPart {
    pub fn to_mesh_part(&self) -> MeshPart {
        MeshPart {
            positions: self
                .positions
                .iter()
                .map(|point| point.to_array())
                .collect(),
            normals: self
                .normals
                .iter()
                .map(|normal| normal.to_array())
                .collect(),
            colors: self.colors.clone(),
            indices: self.indices.clone(),
            roughness: self.surface.roughness,
            metallic: self.surface.metallic,
            uvs: self.uvs.clone(),
            tangents: self.tangents.clone(),
            material: Some(self.surface.clone()),
        }
    }

    /// The joint dominating a vertex.
    pub fn joint(&self, vertex: usize) -> Option<&str> {
        self.dominant[vertex].map(|index| self.joint_names[index as usize].as_str())
    }

    /// Drop triangles whose three vertices all belong to the named joints,
    /// as a game hides a surface another asset covers. Returns the triangles dropped.
    pub fn hide_joints(&mut self, joints: &BTreeSet<String>) -> usize {
        let hidden: Vec<bool> = (0..self.positions.len())
            .map(|vertex| {
                self.joint(vertex)
                    .is_some_and(|joint| joints.contains(joint))
            })
            .collect();
        let before = self.indices.len() / 3;
        let kept: Vec<u32> = self
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|triangle| !triangle.iter().all(|&vertex| hidden[vertex as usize]))
            .flatten()
            .copied()
            .collect();
        self.indices = kept;
        before - self.indices.len() / 3
    }
}

/// Skin every mesh of `model` with `skeleton` posed as `world`, in node order.
pub fn skin(model: &Model, skeleton: &Skeleton, world: &[Mat4]) -> Result<Vec<PosedPart>> {
    pose_parts(model, Some((skeleton, world)))
}

/// Every mesh of `model` in its rest pose, skinned with its own skeleton when it has one.
pub fn rest(model: &Model) -> Result<Vec<PosedPart>> {
    if model.joint_nodes().is_empty() {
        return pose_parts(model, None);
    }
    let skeleton = model.skeleton()?;
    let world = skeleton.world(&skeleton.rest_pose());
    skin(model, &skeleton, &world)
}

fn pose_parts(model: &Model, posed: Option<(&Skeleton, &[Mat4])>) -> Result<Vec<PosedPart>> {
    let rest = model.rest_nodes();
    let file_joints: BTreeSet<usize> = model.joint_nodes().into_iter().collect();
    let mut parts = Vec::new();
    for (index, node) in model.nodes.iter().enumerate() {
        let Some(mesh_index) = node.mesh else {
            continue;
        };
        let mesh = &model.meshes[mesh_index];
        let skin = node.skin.map(|skin| &model.skins[skin]);
        let (matrices, joint_names): (Vec<Mat4>, Vec<String>) = match skin {
            Some(skin) => {
                let names: Vec<String> = skin
                    .joints
                    .iter()
                    .map(|&joint| model.nodes[joint].name.clone())
                    .collect();
                let (skeleton, world) = posed.ok_or_else(|| {
                    ModelError::invalid(format!("{} is skinned but has no skeleton", mesh.name))
                })?;
                let matrices = skinning_matrices(skeleton, world, &names, &skin.inverse_bind)
                    .map_err(|error| {
                        ModelError::invalid(format!("{}: {}", mesh.name, ErrorChain(&error)))
                    })?;
                (matrices, names)
            }
            None => rigid(model, &rest, &file_joints, index, posed),
        };
        let binding = Binding {
            skinned: skin.is_some(),
            matrices: &matrices,
            joint_names: &joint_names,
        };
        for (number, primitive) in mesh.primitives.iter().enumerate() {
            let label = format!("{}/{number}", mesh.name);
            parts.push(pose_primitive(
                model,
                &mesh.weights,
                primitive,
                label,
                &binding,
            )?);
        }
    }
    if parts.is_empty() {
        return Err(ModelError::invalid("The model has no meshes to pose"));
    }
    Ok(parts)
}

/// How a mesh's vertices follow the skeleton.
struct Binding<'a> {
    skinned: bool,
    /// One per skin joint, or the single matrix of a rigid mesh.
    matrices: &'a [Mat4],
    joint_names: &'a [String],
}

fn pose_primitive(
    model: &Model,
    weights: &[f32],
    primitive: &crate::Primitive,
    label: String,
    binding: &Binding,
) -> Result<PosedPart> {
    if primitive.mode != "triangles" {
        return Err(ModelError::invalid(format!(
            "{label} draws {}; only triangle meshes can be posed",
            primitive.mode
        )));
    }
    let material = primitive
        .material
        .map_or_else(Material::fallback, |material| {
            model.materials[material].clone()
        });
    let (positions, normals) = morphed(primitive, weights);
    let count = positions.len();
    let mut posed_positions = Vec::with_capacity(count);
    let mut posed_normals = Vec::with_capacity(count);
    let mut posed_tangents = primitive
        .tangents
        .as_ref()
        .map(|_| Vec::with_capacity(count));
    let mut dominant = Vec::with_capacity(count);
    for vertex in 0..count {
        let (blend, heaviest) = match (binding.skinned, &primitive.joints, &primitive.weights) {
            (true, Some(joint_sets), Some(weight_sets)) => blend(
                binding.matrices,
                joint_sets[vertex],
                weight_sets[vertex],
                &label,
            )?,
            (true, _, _) => {
                return Err(ModelError::invalid(format!(
                    "{label} is on a skinned node but has no JOINTS_0 and WEIGHTS_0"
                )));
            }
            (false, _, _) => (
                binding.matrices[0],
                (!binding.joint_names.is_empty()).then_some(0),
            ),
        };
        posed_positions.push(blend.transform_point3(positions[vertex]));
        posed_normals.push(turn(blend, normals[vertex]));
        if let (Some(posed), Some(tangents)) = (&mut posed_tangents, &primitive.tangents) {
            let [x, y, z, sign] = tangents[vertex];
            let [x, y, z] = turn(blend, Vec3::new(x, y, z)).to_array();
            posed.push([x, y, z, sign]);
        }
        dominant.push(heaviest);
    }
    let colors = (0..count)
        .map(|vertex| {
            let tint = primitive
                .colors
                .as_ref()
                .map_or([1.; 4], |colors| colors[vertex]);
            std::array::from_fn(|channel| {
                (material.base_color[channel] * tint[channel]).clamp(0., 1.)
            })
        })
        .collect();
    Ok(PosedPart {
        material: material.name.clone(),
        surface: surface(model, &material)
            .map_err(|reason| ModelError::invalid(format!("{label}: {reason}")))?,
        label,
        positions: posed_positions,
        normals: posed_normals,
        colors,
        uvs: primitive.uvs.clone(),
        tangents: posed_tangents,
        indices: primitive.indices.clone(),
        joint_names: binding.joint_names.to_vec(),
        dominant,
    })
}

/// A direction turned by a posing matrix, kept unit length.
fn turn(matrix: Mat4, direction: Vec3) -> Vec3 {
    matrix
        .transform_vector3(direction)
        .try_normalize()
        .unwrap_or(Vec3::Y)
}

/// The material to draw a posed part with. Its base colour is white
/// because the part's vertex colours carry it, so overlays that recolour
/// vertices replace it.
fn surface(model: &Model, material: &Material) -> std::result::Result<PbrMaterial, String> {
    let path = match (&model.path, material.textures().next()) {
        (Some(path), _) => path.as_path(),
        // Untextured, so no image is ever read from the file.
        (None, None) => std::path::Path::new(""),
        (None, Some(_)) => {
            return Err(format!(
                "material {} is textured, so the model must be read from a file",
                material.name
            ));
        }
    };
    let mut surface = material.pbr(path);
    surface.base_color = [1.; 4];
    surface.metallic = surface.metallic.clamp(0., 1.);
    surface.roughness = surface.roughness.clamp(0., 1.);
    Ok(surface)
}

/// The matrix for a mesh without a skin: it follows the nearest joint above
/// it when the skeleton has that joint, or keeps its place in the file.
fn rigid(
    model: &Model,
    rest: &[Mat4],
    file_joints: &BTreeSet<usize>,
    node: usize,
    posed: Option<(&Skeleton, &[Mat4])>,
) -> (Vec<Mat4>, Vec<String>) {
    let followed = model.joint_ancestor(node, file_joints).and_then(|joint| {
        let name = &model.nodes[joint].name;
        let (skeleton, world) = posed?;
        skeleton
            .joint(name)
            .map(|index| (world[index] * rest[joint].inverse() * rest[node], name))
    });
    match followed {
        Some((matrix, name)) => (vec![matrix], vec![name.clone()]),
        None => (vec![rest[node]], Vec::new()),
    }
}

/// Linear-blend skinning matrix for one vertex, and its heaviest joint.
fn blend(
    matrices: &[Mat4],
    joints: [u16; 4],
    weights: [f32; 4],
    label: &str,
) -> Result<(Mat4, Option<u16>)> {
    let total: f32 = weights.iter().sum();
    if total <= 1e-6 {
        return Err(ModelError::invalid(format!(
            "{label} has a vertex with no joint weight"
        )));
    }
    let mut matrix = Mat4::ZERO;
    let mut heaviest = (0., None);
    for (joint, weight) in joints.into_iter().zip(weights) {
        if weight <= 0. {
            continue;
        }
        let joint_matrix = matrices.get(joint as usize).ok_or_else(|| {
            ModelError::invalid(format!(
                "{label} refers to joint {joint}, past the skin's joints"
            ))
        })?;
        matrix += *joint_matrix * (weight / total);
        if weight > heaviest.0 {
            heaviest = (weight, Some(joint));
        }
    }
    Ok((matrix, heaviest.1))
}

/// Positions and normals with the mesh's default morph target weights applied.
fn morphed(primitive: &crate::Primitive, weights: &[f32]) -> (Vec<Vec3>, Vec<Vec3>) {
    let mut positions = primitive.positions.clone();
    let mut normals = primitive.normals.clone();
    for (target, &weight) in primitive.targets.iter().zip(weights) {
        if weight == 0. {
            continue;
        }
        if let Some(deltas) = &target.positions {
            for (position, delta) in positions.iter_mut().zip(deltas) {
                *position += *delta * weight;
            }
        }
        if let Some(deltas) = &target.normals {
            for (normal, delta) in normals.iter_mut().zip(deltas) {
                *normal += *delta * weight;
            }
        }
    }
    (positions, normals)
}

//! Read a glTF file into plain arrays that the rest of the crate poses and reports on.

use std::path::Path;

use base64::Engine as _;
use glam::{Mat4, Quat, Vec3};

use crate::{ModelError, Result};
use steelgum::error_chain::ErrorChain;

/// Larger files are almost certainly not a game model, and reading them would stall a tool call.
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// A glTF file's nodes, meshes, materials, skins and animation clips.
#[derive(Clone, Debug)]
pub struct Model {
    pub nodes: Vec<Node>,
    /// The default scene's root nodes, or every parentless node when the file names no scene.
    pub roots: Vec<usize>,
    pub meshes: Vec<Mesh>,
    pub materials: Vec<Material>,
    pub skins: Vec<Skin>,
    pub animations: Vec<Animation>,
}

#[derive(Clone, Debug)]
pub struct Node {
    /// The glTF name, or `node{index}` when it has none.
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub mesh: Option<usize>,
    pub skin: Option<usize>,
}

impl Node {
    pub fn local(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub name: String,
    pub primitives: Vec<Primitive>,
    /// Default morph target weights.
    pub weights: Vec<f32>,
    /// Morph target names from the mesh's `extras.targetNames`, when the exporter wrote them.
    pub target_names: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Primitive {
    /// glTF primitive mode, such as `triangles`.
    pub mode: &'static str,
    pub attributes: Vec<String>,
    pub positions: Vec<Vec3>,
    /// Read from the file, or computed from the triangles when the file has none.
    pub normals: Vec<Vec3>,
    pub colors: Option<Vec<[f32; 4]>>,
    pub joints: Option<Vec<[u16; 4]>>,
    pub weights: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u32>,
    pub material: Option<usize>,
    pub targets: Vec<MorphTarget>,
}

#[derive(Clone, Debug, Default)]
pub struct MorphTarget {
    pub positions: Option<Vec<Vec3>>,
    pub normals: Option<Vec<Vec3>>,
}

#[derive(Clone, Debug)]
pub struct Material {
    pub name: String,
    /// Linear RGBA.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    /// Which texture slots are filled, such as `base_color` or `normal`.
    pub textures: Vec<&'static str>,
    pub alpha_mode: &'static str,
    pub double_sided: bool,
}

impl Material {
    /// glTF's default material for primitives that name none.
    pub fn fallback() -> Self {
        Self {
            name: "default".to_owned(),
            base_color: [1.; 4],
            metallic: 1.,
            roughness: 1.,
            textures: Vec::new(),
            alpha_mode: "opaque",
            double_sided: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Skin {
    pub name: String,
    /// Node indices of the joints, in the order `JOINTS_0` refers to them.
    pub joints: Vec<usize>,
    pub inverse_bind: Vec<Mat4>,
    pub skeleton: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Animation {
    pub name: String,
    pub channels: Vec<Channel>,
}

impl Animation {
    /// The last keyframe time in seconds.
    pub fn duration(&self) -> f32 {
        self.channels
            .iter()
            .filter_map(|channel| channel.times.last().copied())
            .fold(0., f32::max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Property {
    Translation,
    Rotation,
    Scale,
    Weights,
}

impl Property {
    pub fn name(self) -> &'static str {
        match self {
            Self::Translation => "translation",
            Self::Rotation => "rotation",
            Self::Scale => "scale",
            Self::Weights => "weights",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Linear,
    Step,
    CubicSpline,
}

#[derive(Clone, Debug)]
pub struct Channel {
    pub node: usize,
    pub property: Property,
    pub interpolation: Interpolation,
    pub times: Vec<f32>,
    /// Keyframe values, flattened. A cubic spline stores in-tangent, value
    /// and out-tangent for each keyframe.
    pub values: Vec<f32>,
}

impl Model {
    /// Read a `.glb` or `.gltf` file, with `.gltf` buffers beside it or embedded as data URIs.
    pub fn load(path: &Path) -> Result<Self> {
        let shown = path.display().to_string();
        let io = |source| ModelError::Io {
            path: shown.clone(),
            source,
        };
        let size = std::fs::metadata(path).map_err(io)?.len();
        if size > MAX_FILE_BYTES {
            return Err(ModelError::invalid(format!(
                "{shown} is {size} bytes; models over {MAX_FILE_BYTES} bytes are not read"
            )));
        }
        let bytes = std::fs::read(path).map_err(io)?;
        Self::from_slice(&bytes, path.parent().unwrap_or(Path::new("."))).map_err(|error| {
            match error {
                ModelError::Gltf { source, .. } => ModelError::Gltf {
                    path: shown.clone(),
                    source,
                },
                ModelError::Invalid(message) => ModelError::invalid(format!("{shown}: {message}")),
                other => other,
            }
        })
    }

    /// Parse glTF or GLB bytes. `folder` resolves external buffer files.
    pub fn from_slice(bytes: &[u8], folder: &Path) -> Result<Self> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|source| ModelError::Gltf {
            path: String::new(),
            source,
        })?;
        let buffers = buffers(&gltf, folder)?;
        let data = |buffer: gltf::Buffer| buffers.get(buffer.index()).map(Vec::as_slice);
        let document = &gltf.document;

        let mut nodes: Vec<Node> = document
            .nodes()
            .map(|node| {
                let (translation, rotation, scale) = node.transform().decomposed();
                Node {
                    name: node
                        .name()
                        .map_or_else(|| format!("node{}", node.index()), str::to_owned),
                    parent: None,
                    children: node.children().map(|child| child.index()).collect(),
                    translation: Vec3::from_array(translation),
                    rotation: Quat::from_array(rotation).normalize(),
                    scale: Vec3::from_array(scale),
                    mesh: node.mesh().map(|mesh| mesh.index()),
                    skin: node.skin().map(|skin| skin.index()),
                }
            })
            .collect();
        for index in 0..nodes.len() {
            for child in nodes[index].children.clone() {
                if nodes[child].parent.is_some() {
                    return Err(ModelError::invalid(format!(
                        "node {} has more than one parent",
                        nodes[child].name
                    )));
                }
                nodes[child].parent = Some(index);
            }
        }
        let roots = match document
            .default_scene()
            .or_else(|| document.scenes().next())
        {
            Some(scene) => scene.nodes().map(|node| node.index()).collect(),
            None => (0..nodes.len())
                .filter(|&index| nodes[index].parent.is_none())
                .collect(),
        };

        let meshes = document
            .meshes()
            .map(|mesh| read_mesh(&mesh, &data))
            .collect::<Result<_>>()?;
        let materials = document.materials().map(read_material).collect();
        let skins = document
            .skins()
            .map(|skin| {
                let joints: Vec<usize> = skin.joints().map(|joint| joint.index()).collect();
                let inverse_bind = match skin.reader(data).read_inverse_bind_matrices() {
                    Some(matrices) => matrices.map(|m| Mat4::from_cols_array_2d(&m)).collect(),
                    None => vec![Mat4::IDENTITY; joints.len()],
                };
                if inverse_bind.len() != joints.len() {
                    return Err(ModelError::invalid(format!(
                        "skin {} has {} joints but {} inverse bind matrices",
                        skin.index(),
                        joints.len(),
                        inverse_bind.len()
                    )));
                }
                Ok(Skin {
                    name: skin
                        .name()
                        .map_or_else(|| format!("skin{}", skin.index()), str::to_owned),
                    joints,
                    inverse_bind,
                    skeleton: skin.skeleton().map(|node| node.index()),
                })
            })
            .collect::<Result<_>>()?;
        let animations = document
            .animations()
            .map(|animation| read_animation(&animation, &data))
            .collect::<Result<_>>()?;
        Ok(Self {
            nodes,
            roots,
            meshes,
            materials,
            skins,
            animations,
        })
    }

    /// Every node that is a joint of some skin, in node order.
    pub fn joint_nodes(&self) -> Vec<usize> {
        let mut joints: Vec<usize> = self
            .skins
            .iter()
            .flat_map(|skin| skin.joints.iter().copied())
            .collect();
        joints.sort_unstable();
        joints.dedup();
        joints
    }
}

fn buffers(gltf: &gltf::Gltf, folder: &Path) -> Result<Vec<Vec<u8>>> {
    gltf.document
        .buffers()
        .map(|buffer| {
            let bytes = match buffer.source() {
                gltf::buffer::Source::Bin => gltf
                    .blob
                    .clone()
                    .ok_or_else(|| ModelError::invalid("the GLB binary chunk is missing"))?,
                gltf::buffer::Source::Uri(uri) => match uri.strip_prefix("data:") {
                    Some(data) => {
                        let (_, encoded) = data.split_once(";base64,").ok_or_else(|| {
                            ModelError::invalid("a data URI buffer is not base64")
                        })?;
                        base64::engine::general_purpose::STANDARD
                            .decode(encoded)
                            .map_err(|error| {
                                ModelError::invalid(format!(
                                    "a data URI buffer is invalid: {}",
                                    ErrorChain(&error)
                                ))
                            })?
                    }
                    None => {
                        let path = folder.join(uri);
                        std::fs::read(&path).map_err(|source| ModelError::Io {
                            path: path.display().to_string(),
                            source,
                        })?
                    }
                },
            };
            if bytes.len() < buffer.length() {
                return Err(ModelError::invalid(format!(
                    "buffer {} holds {} bytes but declares {}",
                    buffer.index(),
                    bytes.len(),
                    buffer.length()
                )));
            }
            Ok(bytes)
        })
        .collect()
}

fn read_mesh<'s, F>(mesh: &gltf::Mesh, data: &F) -> Result<Mesh>
where
    F: Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
{
    let name = mesh
        .name()
        .map_or_else(|| format!("mesh{}", mesh.index()), str::to_owned);
    let primitives = mesh
        .primitives()
        .map(|primitive| {
            read_primitive(&primitive, data.clone()).map_err(|error| {
                ModelError::invalid(format!("mesh {name}: {}", ErrorChain(&error)))
            })
        })
        .collect::<Result<_>>()?;
    let target_names = match mesh.extras() {
        Some(extras) => morph_target_names(extras.get())
            .map_err(|reason| ModelError::invalid(format!("mesh {name}: {reason}")))?,
        // Exporters name morph targets in the mesh extras; a mesh without
        // extras has unnamed targets.
        None => Vec::new(),
    };
    // glTF leaves a mesh's default morph weights out when it has no targets.
    let weights = mesh.weights().map_or_else(Vec::new, <[f32]>::to_vec);
    Ok(Mesh {
        name,
        primitives,
        weights,
        target_names,
    })
}

/// The morph target names an exporter stores as `targetNames` in a mesh's
/// extras. Extras without that field name no targets.
fn morph_target_names(extras: &str) -> std::result::Result<Vec<String>, String> {
    let extras: serde_json::Value = serde_json::from_str(extras)
        .map_err(|error| format!("extras are not valid JSON: {}", ErrorChain(&error)))?;
    let Some(names) = extras.get("targetNames") else {
        return Ok(Vec::new());
    };
    let names = names
        .as_array()
        .ok_or("extras.targetNames must be a list of names")?;
    names
        .iter()
        .map(|name| {
            name.as_str()
                .map(str::to_owned)
                .ok_or_else(|| "extras.targetNames must hold only strings".to_owned())
        })
        .collect()
}

fn read_primitive<'s, F>(primitive: &gltf::Primitive, data: F) -> Result<Primitive>
where
    F: Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
{
    use gltf::mesh::Mode;
    let reader = primitive.reader(data);
    let positions: Vec<Vec3> = reader
        .read_positions()
        .ok_or_else(|| ModelError::invalid("a primitive has no POSITION attribute"))?
        .map(Vec3::from_array)
        .collect();
    let count = positions.len();
    let indices: Vec<u32> = match reader.read_indices() {
        Some(indices) => indices.into_u32().collect(),
        None => (0..count as u32).collect(),
    };
    if let Some(bad) = indices.iter().find(|&&index| index as usize >= count) {
        return Err(ModelError::invalid(format!(
            "index {bad} is past the primitive's {count} vertices"
        )));
    }
    let mode = match primitive.mode() {
        Mode::Points => "points",
        Mode::Lines => "lines",
        Mode::LineLoop => "line_loop",
        Mode::LineStrip => "line_strip",
        Mode::Triangles => "triangles",
        Mode::TriangleStrip => "triangle_strip",
        Mode::TriangleFan => "triangle_fan",
    };
    let normals = match reader.read_normals() {
        Some(normals) => normals.map(Vec3::from_array).collect(),
        None => crate::math::vertex_normals(&positions, &indices),
    };
    let same_count = |name: &str, len: usize| {
        if len == count {
            Ok(())
        } else {
            Err(ModelError::invalid(format!(
                "{name} has {len} entries for {count} vertices"
            )))
        }
    };
    same_count("NORMAL", normals.len())?;
    let colors: Option<Vec<[f32; 4]>> = reader
        .read_colors(0)
        .map(|colors| colors.into_rgba_f32().collect());
    let joints: Option<Vec<[u16; 4]>> = reader
        .read_joints(0)
        .map(|joints| joints.into_u16().collect());
    let weights: Option<Vec<[f32; 4]>> = reader
        .read_weights(0)
        .map(|weights| weights.into_f32().collect());
    for (name, len) in [
        ("COLOR_0", colors.as_ref().map(Vec::len)),
        ("JOINTS_0", joints.as_ref().map(Vec::len)),
        ("WEIGHTS_0", weights.as_ref().map(Vec::len)),
    ] {
        if let Some(len) = len {
            same_count(name, len)?;
        }
    }
    let targets = reader
        .read_morph_targets()
        .map(|(positions, normals, _)| MorphTarget {
            positions: positions.map(|values| values.map(Vec3::from_array).collect()),
            normals: normals.map(|values| values.map(Vec3::from_array).collect()),
        })
        .collect();
    Ok(Primitive {
        mode,
        attributes: primitive
            .attributes()
            .map(|(semantic, _)| semantic.to_string())
            .collect(),
        positions,
        normals,
        colors,
        joints,
        weights,
        indices,
        material: primitive.material().index(),
        targets,
    })
}

fn read_material(material: gltf::Material) -> Material {
    let pbr = material.pbr_metallic_roughness();
    let mut textures = Vec::new();
    for (filled, slot) in [
        (pbr.base_color_texture().is_some(), "base_color"),
        (
            pbr.metallic_roughness_texture().is_some(),
            "metallic_roughness",
        ),
        (material.normal_texture().is_some(), "normal"),
        (material.occlusion_texture().is_some(), "occlusion"),
        (material.emissive_texture().is_some(), "emissive"),
    ] {
        if filled {
            textures.push(slot);
        }
    }
    Material {
        name: match (material.name(), material.index()) {
            (Some(name), _) => name.to_owned(),
            (None, Some(index)) => format!("material{index}"),
            // glTF's default material, used by primitives that name none.
            (None, None) => "default".to_owned(),
        },
        base_color: pbr.base_color_factor(),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        textures,
        alpha_mode: match material.alpha_mode() {
            gltf::material::AlphaMode::Opaque => "opaque",
            gltf::material::AlphaMode::Mask => "mask",
            gltf::material::AlphaMode::Blend => "blend",
        },
        double_sided: material.double_sided(),
    }
}

fn read_animation<'s, F>(animation: &gltf::Animation, data: &F) -> Result<Animation>
where
    F: Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
{
    use gltf::animation::util::ReadOutputs;
    let name = animation
        .name()
        .map_or_else(|| format!("animation{}", animation.index()), str::to_owned);
    let channels = animation
        .channels()
        .map(|channel| {
            let reader = channel.reader(data.clone());
            let times: Vec<f32> = reader
                .read_inputs()
                .ok_or_else(|| {
                    ModelError::invalid(format!("clip {name} has a channel without times"))
                })?
                .collect();
            let (property, values): (Property, Vec<f32>) = match reader.read_outputs() {
                Some(ReadOutputs::Translations(values)) => {
                    (Property::Translation, values.flatten().collect())
                }
                Some(ReadOutputs::Rotations(values)) => {
                    (Property::Rotation, values.into_f32().flatten().collect())
                }
                Some(ReadOutputs::Scales(values)) => (Property::Scale, values.flatten().collect()),
                Some(ReadOutputs::MorphTargetWeights(values)) => {
                    (Property::Weights, values.into_f32().collect())
                }
                None => {
                    return Err(ModelError::invalid(format!(
                        "clip {name} has a channel without values"
                    )));
                }
            };
            let interpolation = match channel.sampler().interpolation() {
                gltf::animation::Interpolation::Linear => Interpolation::Linear,
                gltf::animation::Interpolation::Step => Interpolation::Step,
                gltf::animation::Interpolation::CubicSpline => Interpolation::CubicSpline,
            };
            Ok(Channel {
                node: channel.target().node().index(),
                property,
                interpolation,
                times,
                values,
            })
        })
        .collect::<Result<_>>()?;
    Ok(Animation { name, channels })
}

/// Sample a cubic spline channel at `time`, holding its ends. Each keyframe
/// stores in-tangent, value and out-tangent, `width` floats each.
pub(crate) fn sample_cubic(channel: &Channel, time: f32, width: usize) -> Vec<f32> {
    let times = &channel.times;
    let value = |key: usize, part: usize| -> &[f32] {
        let start = key * width * 3 + part * width;
        &channel.values[start..start + width]
    };
    let last = times.len() - 1;
    if time <= times[0] {
        return value(0, 1).to_vec();
    }
    if time >= times[last] {
        return value(last, 1).to_vec();
    }
    let next = times.partition_point(|&key| key <= time);
    let previous = next - 1;
    let span = times[next] - times[previous];
    let t = (time - times[previous]) / span;
    let (t2, t3) = (t * t, t * t * t);
    let (p0, m0) = (value(previous, 1), value(previous, 2));
    let (p1, m1) = (value(next, 1), value(next, 0));
    (0..width)
        .map(|axis| {
            (2. * t3 - 3. * t2 + 1.) * p0[axis]
                + (t3 - 2. * t2 + t) * span * m0[axis]
                + (-2. * t3 + 3. * t2) * p1[axis]
                + (t3 - t2) * span * m1[axis]
        })
        .collect()
}

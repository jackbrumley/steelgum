//! Read a glTF mesh's primitives: positions, normals, colours, every UV
//! set, tangents, skin weights and morph targets.

use glam::Vec3;

use crate::load::{Mesh, MorphTarget, Primitive};
use crate::material::Material;
use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

pub(crate) fn read_mesh<'s, F>(mesh: &gltf::Mesh, data: &F, materials: &[Material]) -> Result<Mesh>
where
    F: Clone + Fn(gltf::Buffer<'_>) -> Option<&'s [u8]>,
{
    let name = mesh
        .name()
        .map_or_else(|| format!("mesh{}", mesh.index()), str::to_owned);
    let primitives = mesh
        .primitives()
        .map(|primitive| {
            read_primitive(&primitive, data.clone())
                .and_then(|mut read| {
                    add_tangents(&mut read, materials)?;
                    Ok(read)
                })
                .map_err(|error| {
                    ModelError::invalid(format!(
                        "mesh {name} primitive {}: {}",
                        primitive.index(),
                        ErrorChain(&error)
                    ))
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
    let uvs: Vec<Vec<[f32; 2]>> = (0..)
        .map_while(|set| reader.read_tex_coords(set))
        .map(|uvs| uvs.into_f32().collect())
        .collect();
    let tangents: Option<Vec<[f32; 4]>> = reader.read_tangents().map(Iterator::collect);
    for (name, len) in [
        ("COLOR_0", colors.as_ref().map(Vec::len)),
        ("TANGENT", tangents.as_ref().map(Vec::len)),
        ("JOINTS_0", joints.as_ref().map(Vec::len)),
        ("WEIGHTS_0", weights.as_ref().map(Vec::len)),
    ] {
        if let Some(len) = len {
            same_count(name, len)?;
        }
    }
    for (set, list) in uvs.iter().enumerate() {
        same_count(&format!("TEXCOORD_{set}"), list.len())?;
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
        uvs,
        tangents,
        joints,
        weights,
        indices,
        material: primitive.material().index(),
        targets,
    })
}

/// Check every texture's UV set exists, and generate tangents for a normal
/// map when the file has none.
fn add_tangents(primitive: &mut Primitive, materials: &[Material]) -> Result<()> {
    let Some(material) = primitive.material.map(|index| &materials[index]) else {
        return Ok(());
    };
    for (role, texture) in material.textures() {
        if texture.uv_set as usize >= primitive.uvs.len() {
            return Err(ModelError::invalid(format!(
                "material {}: the {role} texture reads TEXCOORD_{}, which the primitive lacks",
                material.name, texture.uv_set
            )));
        }
    }
    let Some(normal) = &material.normal_texture else {
        return Ok(());
    };
    if primitive.tangents.is_none() && primitive.mode == "triangles" {
        let tangents = crate::tangents::generate(
            &primitive.positions,
            &primitive.normals,
            &primitive.uvs[normal.uv_set as usize],
            &primitive.indices,
        )
        .map_err(|error| {
            ModelError::invalid(format!(
                "material {}'s normal map needs tangents, but {}",
                material.name,
                ErrorChain(&error)
            ))
        })?;
        primitive.tangents = Some(tangents);
    }
    Ok(())
}

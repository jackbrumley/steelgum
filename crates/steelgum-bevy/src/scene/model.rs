//! Bevy meshes for Steelgum's static preview models.

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use steelgum::rendering::model::{MeshPart, StaticModel};

/// One drawable part of a preview model.
pub type ModelPart = (Mesh3d, MeshMaterial3d<StandardMaterial>);

/// Turn a validated preview model into meshes, one per distinct material.
pub fn static_model_parts(
    model: StaticModel,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    unlit: bool,
) -> Vec<ModelPart> {
    merge_materials(model.parts)
        .into_iter()
        .map(|part| {
            let mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            )
            .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, part.positions)
            .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, part.normals)
            .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, part.colors)
            .with_inserted_indices(Indices::U32(part.indices));
            let material = materials.add(StandardMaterial {
                perceptual_roughness: part.roughness,
                metallic: part.metallic,
                unlit,
                ..default()
            });
            (Mesh3d(meshes.add(mesh)), MeshMaterial3d(material))
        })
        .collect()
}

/// Join parts that share a material, so a model costs one draw per material.
fn merge_materials(parts: Vec<MeshPart>) -> Vec<MeshPart> {
    let mut merged: Vec<MeshPart> = Vec::new();
    for part in parts {
        if let Some(target) = merged
            .iter_mut()
            .find(|target| target.roughness == part.roughness && target.metallic == part.metallic)
        {
            let first = target.positions.len() as u32;
            target.positions.extend(part.positions);
            target.normals.extend(part.normals);
            target.colors.extend(part.colors);
            target
                .indices
                .extend(part.indices.into_iter().map(|index| index + first));
        } else {
            merged.push(part);
        }
    }
    merged
}

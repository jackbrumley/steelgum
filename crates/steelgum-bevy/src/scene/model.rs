//! Bevy meshes and materials for Steelgum's preview models: baked preview
//! files and CPU-posed glTF geometry alike.

use std::collections::HashMap;
use std::fmt;
use std::path::Path;

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use steelgum::identity::project_files::ProjectFiles;
use steelgum::rendering::material::{ImageRef, PbrMaterial, Sampler};
use steelgum::rendering::model::{MeshPart, StaticModel};
use steelgum_model::images::ImageReader;
use steelgum_platform::error_chain::ErrorChain;

use super::pbr::{SlotImages, standard_material};
use super::texture::texture_image;

/// One drawable part of a preview model.
pub type ModelPart = (Mesh3d, MeshMaterial3d<StandardMaterial>);

/// The Bevy materials and images preview parts are drawn with, made once
/// for each distinct material and image, so a live view that respawns its
/// geometry every frame reuses them. Every Bevy world that draws preview
/// parts (the runner's bound models, isolated renders, strips, the Asset
/// Studio's live view and the scene viewport) holds one, so glTF images and
/// image files are decoded by one reader, `steelgum-model`'s [`ImageReader`].
#[derive(Resource)]
pub struct PreviewMaterials {
    reader: ImageReader,
    images: HashMap<(ImageRef, bool, Sampler), Handle<Image>>,
    materials: Vec<(PbrMaterial, bool, Handle<StandardMaterial>)>,
}

/// A preview part that could not be drawn.
#[derive(Debug)]
pub struct PreviewError {
    /// The part's index in its model, or among its distinct materials when
    /// the material could not be made.
    pub part: usize,
    /// The material's name, when it has one.
    pub material: String,
    pub reason: String,
}

impl fmt::Display for PreviewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "preview part {}", self.part)?;
        if !self.material.is_empty() {
            write!(formatter, " (material {})", self.material)?;
        }
        write!(formatter, ": {}", self.reason)
    }
}

impl std::error::Error for PreviewError {}

impl PreviewMaterials {
    /// Relative image paths resolve against `root`, the project folder,
    /// and image file UUIDs through `files`, the project's identified files.
    pub fn new(root: &Path, files: ProjectFiles) -> Self {
        Self {
            reader: ImageReader::new(root, files),
            images: HashMap::new(),
            materials: Vec::new(),
        }
    }

    /// Forget every material and image, so a new subject does not keep the
    /// last one's textures alive.
    pub fn clear(&mut self) {
        self.images.clear();
        self.materials.clear();
    }

    fn material(
        &mut self,
        description: &PbrMaterial,
        unlit: bool,
        materials: &mut Assets<StandardMaterial>,
        images: &mut Assets<Image>,
    ) -> Result<Handle<StandardMaterial>, String> {
        if let Some((_, _, handle)) = self
            .materials
            .iter()
            .find(|(known, known_unlit, _)| known == description && *known_unlit == unlit)
        {
            return Ok(handle.clone());
        }
        let resolved = SlotImages::resolve(description, |slot, srgb| {
            let key = (slot.image.clone(), srgb, slot.sampler);
            if let Some(handle) = self.images.get(&key) {
                return Ok(handle.clone());
            }
            let pixels = self
                .reader
                .pixels(&slot.image)
                .map_err(|error| ErrorChain(&error).to_string())?;
            let handle = images.add(texture_image(pixels, srgb, slot.sampler)?);
            self.images.insert(key, handle.clone());
            Ok(handle)
        })?;
        let mut material = standard_material(description, resolved);
        material.unlit |= unlit;
        let handle = materials.add(material);
        self.materials
            .push((description.clone(), unlit, handle.clone()));
        Ok(handle)
    }
}

/// Turn a preview model into meshes, one per distinct material, drawn with
/// the world's [`PreviewMaterials`].
pub fn static_model_parts(
    world: &mut World,
    model: StaticModel,
    unlit: bool,
) -> Result<Vec<ModelPart>, PreviewError> {
    for (index, part) in model.parts.iter().enumerate() {
        part.check_surface().map_err(|reason| PreviewError {
            part: index,
            material: part.surface().name,
            reason,
        })?;
    }
    world.resource_scope(|world, mut previews: Mut<PreviewMaterials>| {
        world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            world.resource_scope(|world, mut images: Mut<Assets<Image>>| {
                let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
                merge_materials(model.parts)
                    .into_iter()
                    .enumerate()
                    .map(|(index, part)| {
                        let surface = part.surface();
                        let material = previews
                            .material(&surface, unlit, &mut materials, &mut images)
                            .map_err(|reason| PreviewError {
                                part: index,
                                material: surface.name.clone(),
                                reason,
                            })?;
                        Ok((Mesh3d(meshes.add(mesh(part))), MeshMaterial3d(material)))
                    })
                    .collect()
            })
        })
    })
}

fn mesh(part: MeshPart) -> Mesh {
    let mut mesh = Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, part.positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, part.normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, part.colors)
    .with_inserted_indices(Indices::U32(part.indices));
    // Bevy's material reads two UV sets; a texture on a later one is
    // rejected when its material is resolved.
    for (attribute, uvs) in [Mesh::ATTRIBUTE_UV_0, Mesh::ATTRIBUTE_UV_1]
        .into_iter()
        .zip(part.uvs)
    {
        mesh.insert_attribute(attribute, uvs);
    }
    if let Some(tangents) = part.tangents {
        mesh.insert_attribute(Mesh::ATTRIBUTE_TANGENT, tangents);
    }
    mesh
}

/// Join parts that share a material and vertex layout, so a model costs
/// one draw per material.
fn merge_materials(parts: Vec<MeshPart>) -> Vec<MeshPart> {
    let mut merged: Vec<MeshPart> = Vec::new();
    for mut part in parts {
        part.uvs.truncate(2);
        let target = merged.iter_mut().find(|target| {
            target.surface() == part.surface()
                && target.uvs.len() == part.uvs.len()
                && target.tangents.is_some() == part.tangents.is_some()
        });
        let Some(target) = target else {
            merged.push(part);
            continue;
        };
        let first = target.positions.len() as u32;
        target.positions.extend(part.positions);
        target.normals.extend(part.normals);
        target.colors.extend(part.colors);
        for (into, from) in target.uvs.iter_mut().zip(part.uvs) {
            into.extend(from);
        }
        if let (Some(into), Some(from)) = (&mut target.tangents, part.tangents) {
            into.extend(from);
        }
        target
            .indices
            .extend(part.indices.into_iter().map(|index| index + first));
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(material: Option<PbrMaterial>, uvs: usize) -> MeshPart {
        let surface = material.clone().unwrap_or(PbrMaterial::plain(0.5, 0.));
        MeshPart {
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            normals: vec![[0., 0., 1.]; 3],
            colors: vec![[1.; 4]; 3],
            indices: vec![0, 1, 2],
            roughness: surface.roughness,
            metallic: surface.metallic,
            uvs: vec![vec![[0.25, 0.75]; 3]; uvs],
            tangents: None,
            material,
        }
    }

    #[test]
    fn parts_merge_by_material_and_layout_and_keep_their_uvs() {
        let shiny = PbrMaterial::plain(0.1, 1.);
        let merged = merge_materials(vec![
            part(None, 1),
            part(Some(shiny.clone()), 1),
            part(None, 1),
            part(None, 0),
            part(Some(shiny), 3),
        ]);
        let counts: Vec<_> = merged
            .iter()
            .map(|part| (part.positions.len(), part.uvs.len()))
            .collect();
        // The plain parts with one UV set merge; the shiny parts differ in
        // UV sets once the third, which Bevy cannot draw, is dropped.
        assert_eq!(counts, [(6, 1), (3, 1), (3, 0), (3, 2)]);
        assert_eq!(merged[0].indices, [0, 1, 2, 3, 4, 5]);
        assert_eq!(merged[0].uvs[0].len(), 6);
        let built = mesh(merged[3].clone());
        assert!(built.attribute(Mesh::ATTRIBUTE_UV_1).is_some());
    }
}

use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result};
use bevy::{
    asset::RenderAssetUsages,
    ecs as bevy_ecs,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use steelgum::{
    SceneObject,
    project::resolve_project_path,
    rendering::model::{MeshPart, StaticModel},
};
use steelgum_bevy::scene::SceneMesh;

use super::View;

#[derive(Component, Clone, Copy)]
pub(super) struct Anchor(Vec3);

impl Anchor {
    pub(super) fn origin(self, center: [f32; 3], size: [f32; 3]) -> Vec3 {
        Vec3::from_array(center) + self.0 * Vec3::from_array(size)
    }
}

type Part = (Mesh3d, MeshMaterial3d<StandardMaterial>);

#[derive(Default)]
pub(super) struct Models<'a> {
    objects: HashMap<&'a str, (&'a Path, Anchor)>,
    assets: HashMap<&'a Path, Vec<Part>>,
}

pub(super) fn load<'a>(world: &mut World, view: &'a View, unlit: bool) -> Models<'a> {
    let mut models = Models::default();
    let Some((root, profile)) = view.project_root.as_deref().zip(view.scene_rendering()) else {
        return models;
    };
    for binding in &profile.preview_models {
        let asset = binding.asset.as_path();
        let parts = models.assets.entry(asset).or_insert_with(|| {
            load_asset(world, root, asset, unlit).unwrap_or_else(|error| {
                eprintln!(
                    "Could not load preview model {}: {error:#}",
                    asset.display()
                );
                Vec::new()
            })
        });
        if !parts.is_empty() {
            let anchor = Anchor(Vec3::from_array(binding.anchor));
            for id in &binding.objects {
                models.objects.insert(id, (asset, anchor));
            }
        }
    }
    models
}

impl Models<'_> {
    pub(super) fn spawn(&self, world: &mut World, object: &SceneObject) -> bool {
        let Some(&(asset, anchor)) = self.objects.get(object.id.as_str()) else {
            return false;
        };
        let parent = world
            .spawn((
                SceneMesh {
                    id: object.id.clone(),
                    rest_y: object.center[1],
                },
                anchor,
                Transform::from_translation(anchor.origin(object.center, object.size)),
                Visibility::default(),
            ))
            .id();
        for (mesh, material) in &self.assets[asset] {
            world.spawn((
                mesh.clone(),
                material.clone(),
                Transform::IDENTITY,
                ChildOf(parent),
            ));
        }
        true
    }
}

fn load_asset(world: &mut World, root: &Path, asset: &Path, unlit: bool) -> Result<Vec<Part>> {
    let path = resolve_project_path(root, asset)?;
    let model = Context::with_context(StaticModel::read(&path), || {
        format!("Reading {}", path.display())
    })?;
    Ok(merge_materials(model.parts)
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
            let mesh = world.resource_mut::<Assets<Mesh>>().add(mesh);
            let material = world
                .resource_mut::<Assets<StandardMaterial>>()
                .add(StandardMaterial {
                    perceptual_roughness: part.roughness,
                    metallic: part.metallic,
                    unlit,
                    ..default()
                });
            (Mesh3d(mesh), MeshMaterial3d(material))
        })
        .collect())
}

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

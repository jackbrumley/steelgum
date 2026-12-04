use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result};
use bevy::{ecs as bevy_ecs, prelude::*};
use steelgum::{SceneObject, project::resolve_project_path, rendering::model::StaticModel};
use steelgum_bevy::scene::{ModelPart, SceneMesh, static_model_parts};

use super::View;
use steelgum::error_chain::ErrorChain;

#[derive(Component, Clone, Copy)]
pub(super) struct Anchor(Vec3);

impl Anchor {
    pub(super) fn origin(self, center: [f32; 3], size: [f32; 3]) -> Vec3 {
        Vec3::from_array(center) + self.0 * Vec3::from_array(size)
    }
}

#[derive(Default)]
pub(super) struct Models<'a> {
    objects: HashMap<&'a str, (&'a Path, Anchor)>,
    assets: HashMap<&'a Path, Vec<ModelPart>>,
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
                steelgum::log::warn(format_args!(
                    "Could not load preview model {}: {}",
                    asset.display(),
                    ErrorChain(error.as_ref())
                ));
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

fn load_asset(world: &mut World, root: &Path, asset: &Path, unlit: bool) -> Result<Vec<ModelPart>> {
    let path = resolve_project_path(root, asset)?;
    let model = Context::with_context(StaticModel::read(&path), || {
        format!("Reading {}", path.display())
    })?;
    Ok(
        world.resource_scope(|world, mut meshes: Mut<Assets<Mesh>>| {
            static_model_parts(
                model,
                &mut meshes,
                &mut world.resource_mut::<Assets<StandardMaterial>>(),
                unlit,
            )
        }),
    )
}

//! A scene's model bindings, loaded as drawable parts.
//!
//! A scene's `rendering.scenes` entry binds model assets to objects, both
//! by UUID (`preview_models`). [`SceneModels::load`] finds each bound
//! asset's file through [`ProjectFiles`], the one resolver of file UUIDs,
//! and reads it once
//! through `steelgum_model::static_model::read`, the one reader of a
//! binding, and turns it into Bevy meshes through the world's
//! [`PreviewMaterials`](super::PreviewMaterials). The editor viewport and the game runner both draw
//! from it, so a binding looks the same in each.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::*;
use steelgum::SceneObject;
use steelgum::identity::Uuid;
use steelgum::identity::project_files::{ProjectFileError, ProjectFiles};
use steelgum::rendering::SceneRendering;
use steelgum::rendering::model::ModelBinding;
use steelgum_model::static_model::{self, StaticModelError};

use super::model::{ModelPart, PreviewError, static_model_parts};
use super::scene_rotation;

/// One object's bound model: its parts and where its origin sits.
#[derive(Clone)]
pub struct BoundModel {
    binding: Arc<ModelBinding>,
    asset: Arc<Path>,
    parts: Arc<[ModelPart]>,
}

impl BoundModel {
    /// The project-relative file the binding's asset UUID names.
    pub fn asset(&self) -> &Path {
        &self.asset
    }

    /// The model's origin from the object's center, in the object's own
    /// axes: the binding's anchor in fractions of `size`.
    pub fn offset(&self, size: [f32; 3]) -> Vec3 {
        Vec3::from_array(self.binding.offset(size))
    }

    /// The model's place in the world for `object`: at its anchor, turned
    /// with the object.
    pub fn transform(&self, object: &SceneObject) -> Transform {
        bound_model_transform(object, &self.binding)
    }

    /// The model's place in its object's box, for a child of the box's
    /// entity, whose transform scales a unit cube by the object's size: the
    /// anchor as a fraction, with the box's scale undone so the model keeps
    /// its authored size.
    pub fn in_box(&self, size: [f32; 3]) -> Transform {
        Transform::from_translation(Vec3::from_array(self.binding.anchor))
            .with_scale(Vec3::from_array(size).recip())
    }

    /// The meshes and materials to spawn, one entity each, at the model's origin.
    pub fn parts(&self) -> &[ModelPart] {
        &self.parts
    }
}

/// Where `binding` places its model for `object`: the origin at the
/// binding's anchor, turned with the object. The editor viewport, the
/// Asset Studio's renders and the runner all place bound models with it.
pub fn bound_model_transform(object: &SceneObject, binding: &ModelBinding) -> Transform {
    let rotation = scene_rotation(object);
    let offset = Vec3::from_array(binding.offset(object.size));
    Transform::from_translation(Vec3::from_array(object.center) + rotation * offset)
        .with_rotation(rotation)
}

/// A bound asset's project-relative file and its drawable parts.
type LoadedAsset = (Arc<Path>, Arc<[ModelPart]>);

/// A scene's bound models by object UUID.
#[derive(Clone, Default)]
pub struct SceneModels {
    objects: HashMap<Uuid, BoundModel>,
}

/// A bound model that could not be drawn.
#[derive(Debug)]
pub enum BoundModelError {
    /// No project file has the asset's UUID. Boxed to keep the error
    /// small to return.
    Find {
        asset: Uuid,
        source: Box<ProjectFileError>,
    },
    /// The asset could not be read: it names the file and the reason.
    Read {
        asset: Uuid,
        source: StaticModelError,
    },
    /// A part's material or texture could not be made.
    Draw {
        asset: Uuid,
        path: PathBuf,
        source: PreviewError,
    },
}

impl fmt::Display for BoundModelError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Find { asset, .. } => write!(formatter, "could not find model {asset}"),
            Self::Read { source, .. } => fmt::Display::fmt(source, formatter),
            Self::Draw { path, .. } => {
                write!(formatter, "could not draw model {}", path.display())
            }
        }
    }
}

impl BoundModelError {
    /// The UUID of the binding's asset that failed.
    pub fn asset(&self) -> Uuid {
        match self {
            Self::Find { asset, .. } | Self::Read { asset, .. } | Self::Draw { asset, .. } => {
                *asset
            }
        }
    }
}

impl std::error::Error for BoundModelError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Find { source, .. } => Some(source.as_ref()),
            Self::Read { source, .. } => source.source(),
            Self::Draw { source, .. } => Some(source),
        }
    }
}

impl SceneModels {
    /// Load every model `profile` binds, each asset once. Needs
    /// [`PreviewMaterials`](super::PreviewMaterials) in `world`. Returns the models that loaded and
    /// an error for each asset that did not; the objects it binds have no
    /// model, and the caller decides whether that stops it.
    pub fn load(
        world: &mut World,
        root: &Path,
        profile: &SceneRendering,
        files: &ProjectFiles,
        unlit: bool,
    ) -> (Self, Vec<BoundModelError>) {
        let mut models = Self::default();
        let mut errors = Vec::new();
        let mut assets: HashMap<Uuid, Option<LoadedAsset>> = HashMap::new();
        for binding in &profile.preview_models {
            let loaded = assets.entry(binding.asset).or_insert_with(|| {
                match load_asset(world, root, binding, files, unlit) {
                    Ok(loaded) => Some(loaded),
                    Err(error) => {
                        errors.push(error);
                        None
                    }
                }
            });
            if let Some((asset, parts)) = loaded {
                models.bind(binding, asset, parts);
            }
        }
        (models, errors)
    }

    fn bind(&mut self, binding: &ModelBinding, asset: &Arc<Path>, parts: &Arc<[ModelPart]>) {
        let model = BoundModel {
            binding: Arc::new(binding.clone()),
            asset: Arc::clone(asset),
            parts: Arc::clone(parts),
        };
        for uuid in &binding.objects {
            self.objects.insert(*uuid, model.clone());
        }
    }

    /// The model bound to the object with this UUID, if any.
    pub fn get(&self, object: Uuid) -> Option<&BoundModel> {
        self.objects.get(&object)
    }

    /// How many objects have a model.
    pub fn len(&self) -> usize {
        self.objects.len()
    }

    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }
}

fn load_asset(
    world: &mut World,
    root: &Path,
    binding: &ModelBinding,
    files: &ProjectFiles,
    unlit: bool,
) -> Result<LoadedAsset, BoundModelError> {
    let uuid = binding.asset;
    let asset = binding
        .asset_path(files)
        .map_err(|source| BoundModelError::Find {
            asset: uuid,
            source: Box::new(source),
        })?;
    let model = static_model::read(root, asset).map_err(|source| BoundModelError::Read {
        asset: uuid,
        source,
    })?;
    let parts =
        static_model_parts(world, model, unlit).map_err(|source| BoundModelError::Draw {
            asset: uuid,
            path: asset.to_owned(),
            source,
        })?;
    Ok((Arc::from(asset), parts.into()))
}

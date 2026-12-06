//! Bevy materials for a project's surface material library.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::*;
use steelgum::SceneObject;
use steelgum::identity::Uuid;
use steelgum::materials::{
    MaterialError, MaterialLibrary, SurfaceMaterial, TextureFiles, UvMapping,
};
use steelgum::rendering::material::{ImageRef, PbrMaterial, Sampler, TextureSlot, UvTransform};

use super::pbr::{SlotImages, standard_material};
use super::texture::load_texture;

/// Drawn on an object whose material the library lacks, so the gap is obvious.
const MISSING: Color = Color::srgb(1., 0., 1.);

/// The library's materials with their textures loaded, shared by every object that uses them.
#[derive(Default, Resource)]
pub struct SurfaceMaterials {
    library: Option<Arc<MaterialLibrary>>,
    /// Each material's surface by its UUID, which scene objects store.
    surfaces: HashMap<Uuid, Surface>,
}

struct Surface {
    template: StandardMaterial,
    base_color: [u8; 3],
    uv: UvMapping,
    object_tint: bool,
}

/// Why a library's textures could not be loaded.
#[derive(Debug)]
pub enum SurfaceError {
    /// A texture UUID names no file, or a file is not a PNG Steelgum draws.
    Library(MaterialError),
    /// A texture file could not be decoded.
    Decode {
        material: String,
        path: PathBuf,
        reason: String,
    },
}

impl fmt::Display for SurfaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Library(_) => write!(formatter, "the material library's textures"),
            Self::Decode {
                material,
                path,
                reason,
            } => write!(
                formatter,
                "material {material:?} texture {}: {reason}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for SurfaceError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Library(error) => Some(error),
            Self::Decode { .. } => None,
        }
    }
}

impl SurfaceMaterials {
    /// Resolve every texture of a validated library to its file and decode
    /// it, in parallel, into `images`.
    pub fn load(
        root: &Path,
        library: Arc<MaterialLibrary>,
        images: &mut Assets<Image>,
    ) -> Result<Self, SurfaceError> {
        let files = library.texture_files(root).map_err(SurfaceError::Library)?;
        let mut wanted: Vec<(&str, &Path, bool)> = Vec::new();
        for material in &library.materials {
            for (role, uuid) in material.textures.files() {
                let srgb = role == "base_color";
                let path = files[&uuid].as_path();
                if !wanted
                    .iter()
                    .any(|(_, seen, linear)| *seen == path && *linear == srgb)
                {
                    wanted.push((material.id.as_str(), path, srgb));
                }
            }
        }
        let decoded = decode_all(root, &wanted)?;
        let mut handles = HashMap::new();
        for ((_, path, srgb), image) in wanted.iter().zip(decoded) {
            handles.insert((path.to_path_buf(), *srgb), images.add(image));
        }
        let surfaces = library
            .materials
            .iter()
            .map(|material| {
                let description = description(material, &files);
                let images = SlotImages::resolve(&description, |slot, srgb| match &slot.image {
                    ImageRef::File { path } => {
                        handles.get(&(path.clone(), srgb)).cloned().ok_or_else(|| {
                            format!("{} was not decoded as this kind of map", path.display())
                        })
                    }
                    // `description` names each texture by the path the
                    // library's texture files resolved.
                    ImageRef::Asset { .. } | ImageRef::Gltf { .. } => {
                        Err("surface materials read image files by path".into())
                    }
                })
                .map_err(|reason| SurfaceError::Decode {
                    material: material.id.clone(),
                    path: root.to_owned(),
                    reason,
                })?;
                let surface = Surface {
                    template: standard_material(&description, images),
                    base_color: material.base_color,
                    uv: material.uv,
                    object_tint: material.object_tint,
                };
                Ok((material.uuid, surface))
            })
            .collect::<Result<_, SurfaceError>>()?;
        Ok(Self {
            library: Some(library),
            surfaces,
        })
    }

    /// The library these materials were loaded from.
    pub fn library(&self) -> Option<&Arc<MaterialLibrary>> {
        self.library.as_ref()
    }

    pub fn definition(&self, uuid: Uuid) -> Option<&SurfaceMaterial> {
        self.library.as_ref()?.material_by_uuid(uuid)
    }

    /// The object's material and, for a textured surface, how its UVs are laid out.
    pub(super) fn material_for(
        &self,
        object: &SceneObject,
        unlit: bool,
    ) -> (StandardMaterial, Option<UvMapping>) {
        let (mut material, uv) = self.surface_for(object, unlit);
        if let Some(light) = object.light {
            // A lamp's box glows in its light's colour.
            material.emissive = srgb(light.color()).to_linear() * super::lights::FIXTURE_GLOW;
        }
        (material, uv)
    }

    fn surface_for(
        &self,
        object: &SceneObject,
        unlit: bool,
    ) -> (StandardMaterial, Option<UvMapping>) {
        let Some(uuid) = object.material else {
            return (flat(object.color, unlit), None);
        };
        let Some(surface) = self.surfaces.get(&uuid) else {
            return (plain(MISSING, unlit), None);
        };
        let mut material = surface.template.clone();
        if surface.object_tint {
            material.base_color = tint(surface.base_color, object.color);
        }
        material.unlit = unlit;
        (material, Some(surface.uv))
    }
}

/// The untextured look of an object without a material.
fn flat(color: [u8; 3], unlit: bool) -> StandardMaterial {
    plain(srgb(color), unlit)
}

fn plain(color: Color, unlit: bool) -> StandardMaterial {
    let mut description = PbrMaterial::plain(0.9, 0.);
    description.base_color = color.to_linear().to_f32_array();
    description.unlit = unlit;
    StandardMaterial {
        // The same colour, kept in the authored sRGB form, so a game that
        // compares an object's material colour with its `color` matches.
        base_color: color,
        ..standard_material(&description, SlotImages::default())
    }
}

/// A library material as the description every renderer draws.
///
/// The ORM texture packs occlusion, roughness and metalness as glTF does,
/// so it fills both the occlusion and the metallic-roughness slot.
fn description(material: &SurfaceMaterial, files: &TextureFiles) -> PbrMaterial {
    let file = |uuid: &Option<Uuid>| {
        uuid.map(|uuid| TextureSlot {
            image: ImageRef::File {
                path: files[&uuid].clone(),
            },
            uv_set: 0,
            transform: UvTransform::IDENTITY,
            sampler: Sampler::default(),
        })
    };
    let mut description = PbrMaterial::plain(material.roughness, material.metallic);
    description.name = material.id.clone();
    description.base_color = srgb(material.base_color).to_linear().to_f32_array();
    description.base_color_texture = file(&material.textures.base_color);
    description.normal_texture = file(&material.textures.normal);
    description.metallic_roughness_texture = file(&material.textures.orm);
    description.occlusion_texture = file(&material.textures.orm);
    description
}

/// The material's base colour multiplied by an object's colour.
///
/// A white base gives the object's colour exactly, so a game that compares or
/// swaps an object's colour on its material sees the authored value.
fn tint(base: [u8; 3], object: [u8; 3]) -> Color {
    if base == [255; 3] {
        return srgb(object);
    }
    let [base, object] = [base, object].map(|color| srgb(color).to_linear());
    Color::LinearRgba(LinearRgba::rgb(
        base.red * object.red,
        base.green * object.green,
        base.blue * object.blue,
    ))
}

fn srgb([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

/// Decode textures on all available cores, keeping the request order.
fn decode_all(root: &Path, wanted: &[(&str, &Path, bool)]) -> Result<Vec<Image>, SurfaceError> {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let chunk = wanted.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = wanted
            .chunks(chunk)
            .map(|batch| {
                scope.spawn(move || {
                    batch
                        .iter()
                        .map(|(material, path, srgb)| {
                            load_texture(&root.join(path), *srgb).map_err(|reason| {
                                SurfaceError::Decode {
                                    material: (*material).to_owned(),
                                    path: path.to_path_buf(),
                                    reason,
                                }
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        let mut images = Vec::with_capacity(wanted.len());
        for worker in workers {
            images.extend(worker.join().map_err(|_| SurfaceError::Decode {
                material: String::new(),
                path: root.to_owned(),
                reason: "a texture decoding thread panicked".into(),
            })??);
        }
        Ok(images)
    })
}

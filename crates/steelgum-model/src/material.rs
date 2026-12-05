//! A glTF file's metallic-roughness materials, with their texture slots.

use std::path::Path;

use serde::Deserialize;
use steelgum::rendering::material::{
    AlphaMode, ImageRef, PbrMaterial, Sampler, TextureSlot, UvTransform, Wrap,
};
use steelgum_platform::error_chain::ErrorChain;

use crate::{ModelError, Result};

/// A glTF material: factors and the textures that multiply them.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    /// Linear RGBA.
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub base_color_texture: Option<Texture>,
    pub metallic_roughness_texture: Option<Texture>,
    pub normal_texture: Option<Texture>,
    pub occlusion_texture: Option<Texture>,
    /// Linear RGB, with `KHR_materials_emissive_strength` applied.
    pub emissive: [f32; 3],
    pub emissive_texture: Option<Texture>,
    pub alpha: AlphaMode,
    pub double_sided: bool,
    /// `KHR_materials_unlit`.
    pub unlit: bool,
}

/// One texture slot: an image of the file and how it is mapped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Texture {
    /// Index into [`crate::Model::images`].
    pub image: usize,
    pub uv_set: u32,
    pub transform: UvTransform,
    pub sampler: Sampler,
}

impl Material {
    /// glTF's default material for primitives that name none.
    pub fn fallback() -> Self {
        Self {
            name: "default".to_owned(),
            base_color: [1.; 4],
            metallic: 1.,
            roughness: 1.,
            base_color_texture: None,
            metallic_roughness_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            emissive: [0.; 3],
            emissive_texture: None,
            alpha: AlphaMode::Opaque,
            double_sided: false,
            unlit: false,
        }
    }

    /// Every filled texture slot by its glTF role.
    pub fn textures(&self) -> impl Iterator<Item = (&'static str, &Texture)> {
        [
            ("base_color", &self.base_color_texture),
            ("metallic_roughness", &self.metallic_roughness_texture),
            ("normal", &self.normal_texture),
            ("occlusion", &self.occlusion_texture),
            ("emissive", &self.emissive_texture),
        ]
        .into_iter()
        .filter_map(|(role, slot)| Some((role, slot.as_ref()?)))
    }

    /// The material as a renderer-free description whose images are read
    /// from `model`, the file this material came from.
    pub fn pbr(&self, model: &Path) -> PbrMaterial {
        let slot = |texture: &Option<Texture>| {
            texture.map(|texture| TextureSlot {
                image: ImageRef::Gltf {
                    model: model.to_owned(),
                    image: texture.image,
                },
                uv_set: texture.uv_set,
                transform: texture.transform,
                sampler: texture.sampler,
            })
        };
        PbrMaterial {
            name: self.name.clone(),
            base_color: self.base_color,
            base_color_texture: slot(&self.base_color_texture),
            metallic: self.metallic,
            roughness: self.roughness,
            metallic_roughness_texture: slot(&self.metallic_roughness_texture),
            normal_texture: slot(&self.normal_texture),
            occlusion_texture: slot(&self.occlusion_texture),
            emissive: self.emissive,
            emissive_texture: slot(&self.emissive_texture),
            alpha: self.alpha,
            double_sided: self.double_sided,
            unlit: self.unlit,
        }
    }
}

pub(crate) fn read_material(material: &gltf::Material) -> Result<Material> {
    let name = match (material.name(), material.index()) {
        (Some(name), _) => name.to_owned(),
        (None, Some(index)) => format!("material{index}"),
        // glTF's default material, used by primitives that name none.
        (None, None) => "default".to_owned(),
    };
    let context = |role: &str| format!("material {name}: the {role} texture");
    let pbr = material.pbr_metallic_roughness();
    let info = |info: Option<gltf::texture::Info>, role: &str| {
        info.map(|info| {
            let transform = info.texture_transform().map(|transform| {
                (
                    UvTransform {
                        offset: transform.offset(),
                        rotation: transform.rotation(),
                        scale: transform.scale(),
                    },
                    transform.tex_coord(),
                )
            });
            texture(&info.texture(), info.tex_coord(), transform, &context(role))
        })
        .transpose()
    };
    let normal = material
        .normal_texture()
        .map(|normal| {
            let role = context("normal");
            let transform = extension_transform(normal.extension_value(TRANSFORM), &role)?;
            texture(&normal.texture(), normal.tex_coord(), transform, &role)
        })
        .transpose()?;
    let occlusion = material
        .occlusion_texture()
        .map(|occlusion| {
            let role = context("occlusion");
            let transform = extension_transform(occlusion.extension_value(TRANSFORM), &role)?;
            texture(
                &occlusion.texture(),
                occlusion.tex_coord(),
                transform,
                &role,
            )
        })
        .transpose()?;
    let strength = material.emissive_strength().unwrap_or(1.);
    Ok(Material {
        base_color: pbr.base_color_factor(),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        base_color_texture: info(pbr.base_color_texture(), "base colour")?,
        metallic_roughness_texture: info(pbr.metallic_roughness_texture(), "metallic-roughness")?,
        normal_texture: normal,
        occlusion_texture: occlusion,
        emissive: material.emissive_factor().map(|value| value * strength),
        emissive_texture: info(material.emissive_texture(), "emissive")?,
        alpha: match material.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
            gltf::material::AlphaMode::Mask => AlphaMode::Mask {
                cutoff: material.alpha_cutoff().unwrap_or(0.5),
            },
            gltf::material::AlphaMode::Blend => AlphaMode::Blend,
        },
        double_sided: material.double_sided(),
        unlit: material.unlit(),
        name,
    })
}

const TRANSFORM: &str = "KHR_texture_transform";

/// `KHR_texture_transform` on a normal or occlusion texture, which the
/// glTF crate leaves as raw extension JSON.
fn extension_transform(
    value: Option<&serde_json::Value>,
    role: &str,
) -> Result<Option<(UvTransform, Option<u32>)>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        #[serde(default)]
        offset: [f32; 2],
        #[serde(default)]
        rotation: f32,
        #[serde(default = "unit_scale")]
        scale: [f32; 2],
        tex_coord: Option<u32>,
    }
    fn unit_scale() -> [f32; 2] {
        [1.; 2]
    }
    let Some(value) = value else {
        return Ok(None);
    };
    let raw: Raw = serde_json::from_value(value.clone()).map_err(|error| {
        ModelError::invalid(format!(
            "{role} has an invalid {TRANSFORM}: {}",
            ErrorChain(&error)
        ))
    })?;
    Ok(Some((
        UvTransform {
            offset: raw.offset,
            rotation: raw.rotation,
            scale: raw.scale,
        },
        raw.tex_coord,
    )))
}

fn texture(
    texture: &gltf::Texture,
    tex_coord: u32,
    transform: Option<(UvTransform, Option<u32>)>,
    role: &str,
) -> Result<Texture> {
    let (transform, uv_set) = match transform {
        // The extension may move the texture to another UV set.
        Some((transform, Some(set))) => (transform, set),
        Some((transform, None)) => (transform, tex_coord),
        None => (UvTransform::IDENTITY, tex_coord),
    };
    if !transform
        .offset
        .into_iter()
        .chain(transform.scale)
        .chain([transform.rotation])
        .all(f32::is_finite)
    {
        return Err(ModelError::invalid(format!(
            "{role} has a texture transform that is not finite"
        )));
    }
    let sampler = texture.sampler();
    let wrap = |mode: gltf::texture::WrappingMode| match mode {
        gltf::texture::WrappingMode::Repeat => Wrap::Repeat,
        gltf::texture::WrappingMode::MirroredRepeat => Wrap::MirroredRepeat,
        gltf::texture::WrappingMode::ClampToEdge => Wrap::ClampToEdge,
    };
    Ok(Texture {
        image: texture.source().index(),
        uv_set,
        transform,
        sampler: Sampler {
            wrap: [wrap(sampler.wrap_s()), wrap(sampler.wrap_t())],
            nearest: sampler.mag_filter() == Some(gltf::texture::MagFilter::Nearest),
        },
    })
}

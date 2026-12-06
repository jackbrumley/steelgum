//! A physically based surface material, described without a renderer.
//!
//! glTF models and the surface material library both describe their
//! surfaces with [`PbrMaterial`], and the Bevy material builder
//! (`steelgum_bevy::scene::standard_material`) is the one place that turns it
//! into something a renderer draws. The factors and texture channels follow
//! glTF 2.0's metallic-roughness model.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::identity::Uuid;

/// How a surface looks: colour, metalness, roughness, normal, occlusion and
/// emission, each a factor optionally multiplied by a texture.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PbrMaterial {
    /// Shown in errors, such as the glTF material name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Linear RGBA, multiplied by the base colour texture and vertex colours.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub base_color: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_color_texture: Option<TextureSlot>,
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub metallic: f32,
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub roughness: f32,
    /// Roughness in green and metalness in blue, multiplying the factors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic_roughness_texture: Option<TextureSlot>,
    /// A tangent-space normal map, green up. Parts with one carry tangents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_texture: Option<TextureSlot>,
    /// Ambient occlusion in red.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occlusion_texture: Option<TextureSlot>,
    /// Linear RGB light the surface emits, multiplied by the emissive texture.
    #[serde(
        default,
        skip_serializing_if = "is_black",
        serialize_with = "crate::json_text::stored_f32::array"
    )]
    pub emissive: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emissive_texture: Option<TextureSlot>,
    #[serde(default, skip_serializing_if = "AlphaMode::is_opaque")]
    pub alpha: AlphaMode,
    /// Draw back faces too, lit as front faces.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub double_sided: bool,
    /// Drawn in its colour without lighting, as `KHR_materials_unlit` asks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlit: bool,
}

/// How a surface's alpha is used, as glTF defines it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum AlphaMode {
    /// Alpha is ignored.
    #[default]
    Opaque,
    /// Fragments below `cutoff` are discarded and the rest are opaque.
    Mask {
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        cutoff: f32,
    },
    /// Blended over what is behind.
    Blend,
}

impl AlphaMode {
    fn is_opaque(&self) -> bool {
        *self == Self::Opaque
    }

    /// The glTF name of the mode.
    pub fn name(self) -> &'static str {
        match self {
            Self::Opaque => "opaque",
            Self::Mask { .. } => "mask",
            Self::Blend => "blend",
        }
    }
}

/// One texture of a material, and how it is sampled.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextureSlot {
    pub image: ImageRef,
    /// The UV set the texture reads: 0 for `TEXCOORD_0`.
    #[serde(default)]
    pub uv_set: u32,
    #[serde(default, skip_serializing_if = "UvTransform::is_identity")]
    pub transform: UvTransform,
    #[serde(default)]
    pub sampler: Sampler,
}

/// Where a texture's pixels come from.
///
/// A preview model file in a project names each image by its file UUID
/// (`asset`), so the reference survives a move. Paths are for materials a
/// program builds in memory and files Steelgum writes for one render, such
/// as posed geometry: relative paths resolve against the project root, and
/// render files use absolute paths.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ImageRef {
    /// A PNG or JPEG project file, by the UUID in its `.uid` sidecar.
    Asset {
        #[schemars(extend("x-steelgum-ref" = "asset"))]
        file: Uuid,
    },
    /// An image file by path, such as a surface material's PNG.
    File { path: PathBuf },
    /// An image of a glTF model by path, by its index in the file's `images`.
    Gltf { model: PathBuf, image: usize },
}

impl ImageRef {
    /// Whether the reference names a file by path, which a preview model
    /// in a project may not.
    pub fn is_path(&self) -> bool {
        matches!(self, Self::File { .. } | Self::Gltf { .. })
    }
}

/// `KHR_texture_transform`: UVs are scaled, then rotated counter-clockwise
/// by `rotation` radians, then offset.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UvTransform {
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub offset: [f32; 2],
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub rotation: f32,
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub scale: [f32; 2],
}

impl Default for UvTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl UvTransform {
    pub const IDENTITY: Self = Self {
        offset: [0.; 2],
        rotation: 0.,
        scale: [1.; 2],
    };

    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }
}

/// How a texture repeats and filters, from the glTF sampler.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct Sampler {
    /// Along U, then V.
    pub wrap: [Wrap; 2],
    /// Magnify with the nearest texel instead of blending.
    #[serde(default)]
    pub nearest: bool,
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Wrap {
    #[default]
    Repeat,
    MirroredRepeat,
    ClampToEdge,
}

/// Decoded 8-bit RGBA pixels, row by row from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl PbrMaterial {
    /// An untextured material, as preview parts without a material are drawn.
    pub fn plain(roughness: f32, metallic: f32) -> Self {
        Self {
            name: String::new(),
            base_color: [1.; 4],
            base_color_texture: None,
            metallic,
            roughness,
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
    pub fn textures(&self) -> impl Iterator<Item = (&'static str, &TextureSlot)> {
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

    /// Check the factors and texture transforms are in range.
    pub fn validate(&self) -> Result<(), String> {
        let unit = |value: f32| (0. ..=1.).contains(&value);
        if !self.base_color.into_iter().all(unit) {
            return Err("base_color must lie between 0 and 1".into());
        }
        if !unit(self.metallic) || !unit(self.roughness) {
            return Err("metallic and roughness must lie between 0 and 1".into());
        }
        if !self
            .emissive
            .into_iter()
            .all(|value| value.is_finite() && value >= 0.)
        {
            return Err("emissive must be finite and not negative".into());
        }
        if let AlphaMode::Mask { cutoff } = self.alpha
            && !unit(cutoff)
        {
            return Err("the alpha cutoff must lie between 0 and 1".into());
        }
        for (role, slot) in self.textures() {
            let transform = slot.transform;
            if !transform
                .offset
                .into_iter()
                .chain(transform.scale)
                .chain([transform.rotation])
                .all(f32::is_finite)
            {
                return Err(format!("the {role} texture transform must be finite"));
            }
        }
        Ok(())
    }
}

fn is_black(color: &[f32; 3]) -> bool {
    *color == [0.; 3]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_textured_material_reads_its_slots_and_writes_only_what_is_set() {
        let value = json!({
            "name": "Rifle",
            "base_color": [1, 1, 1, 1],
            "base_color_texture": {"image": {"kind": "gltf", "model": "/a/rifle.glb", "image": 0}},
            "metallic": 0.5,
            "roughness": 1,
            "normal_texture": {
                "image": {"kind": "file", "path": "textures/n.png"},
                "uv_set": 1,
                "transform": {"offset": [0.5, 0], "rotation": 0, "scale": [2, 2]},
                "sampler": {"wrap": ["clamp_to_edge", "mirrored_repeat"], "nearest": true},
            },
            "alpha": {"mode": "mask", "cutoff": 0.25},
            "double_sided": true,
        });
        let material: PbrMaterial = serde_json::from_value(value.clone()).unwrap();
        material.validate().unwrap();
        let roles: Vec<_> = material.textures().map(|(role, _)| role).collect();
        assert_eq!(roles, ["base_color", "normal"]);
        assert_eq!(material.alpha.name(), "mask");
        let normal = material.normal_texture.as_ref().unwrap();
        assert_eq!(
            normal.sampler.wrap,
            [Wrap::ClampToEdge, Wrap::MirroredRepeat]
        );
        let written = serde_json::to_value(&material).unwrap();
        assert!(written.get("emissive").is_none());
        assert!(written["base_color_texture"].get("transform").is_none());
        assert_eq!(
            serde_json::from_value::<PbrMaterial>(written).unwrap(),
            material
        );
    }

    #[test]
    fn out_of_range_factors_are_rejected() {
        let mut material = PbrMaterial::plain(0.5, 0.);
        material.base_color = [1.5, 0., 0., 1.];
        assert!(material.validate().unwrap_err().contains("base_color"));
        let mut material = PbrMaterial::plain(0.5, 0.);
        material.alpha = AlphaMode::Mask { cutoff: 2. };
        assert!(material.validate().unwrap_err().contains("cutoff"));
        let mut material = PbrMaterial::plain(0.5, 0.);
        material.emissive = [f32::NAN, 0., 0.];
        assert!(material.validate().is_err());
    }
}

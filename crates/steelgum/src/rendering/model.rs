//! Static triangle geometry baked from a game's visual assets.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::material::PbrMaterial;

const MAX_MODEL_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelBinding {
    pub asset: PathBuf,
    pub objects: Vec<String>,
    /// Origin relative to the object's center, in fractions of its size.
    #[serde(default = "bottom_center")]
    pub anchor: [f32; 3],
}

const fn bottom_center() -> [f32; 3] {
    [0., -0.5, 0.]
}

impl ModelBinding {
    /// The model's origin in the object's own axes, from the object's
    /// center: the anchor's fractions of `size`. A renderer turns it with
    /// the object, so the model turns with its box.
    pub fn offset(&self, size: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| self.anchor[axis] * size[axis])
    }
}

/// What kind of file a model binding's asset is. The file extension
/// decides it: every reader of a binding goes through [`ModelFormat::of`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelFormat {
    /// A `.glb` or `.gltf` file, drawn at rest with its textures.
    Gltf,
    /// A baked preview model `.json` ([`StaticModel`]).
    Preview,
}

impl ModelFormat {
    pub fn of(asset: &Path) -> Result<Self, String> {
        match asset.extension().and_then(|extension| extension.to_str()) {
            Some("glb" | "gltf") => Ok(Self::Gltf),
            Some("json") => Ok(Self::Preview),
            _ => Err(format!(
                "{} is not a .glb, .gltf or preview model .json file",
                asset.display()
            )),
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StaticModel {
    pub parts: Vec<MeshPart>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPart {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Linear RGBA vertex colours.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    /// Texture coordinates, one list per UV set with a pair per vertex.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uvs: Vec<Vec<[f32; 2]>>,
    /// Unit tangents with the bitangent sign in `w`, required with a normal map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tangents: Option<Vec<[f32; 4]>>,
    /// The full surface, for textured parts. Its `roughness` and `metallic`
    /// equal the part's own; vertex colours multiply its base colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<PbrMaterial>,
}

impl StaticModel {
    pub fn read(path: &Path) -> io::Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_MODEL_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_MODEL_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "preview model exceeds 4 MiB",
            ));
        }
        let model: Self = serde_json::from_slice(&bytes)?;
        if model.parts.is_empty() || !model.parts.iter().all(MeshPart::valid) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "preview model has invalid triangle data",
            ));
        }
        for (index, part) in model.parts.iter().enumerate() {
            part.check_surface().map_err(|reason| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("preview model part {index}: {reason}"),
                )
            })?;
        }
        Ok(model)
    }
}

impl MeshPart {
    /// An untextured part coloured per vertex, with a plain surface: no UV
    /// sets, no tangents and no material. Code that builds geometry (floors,
    /// overlays, exported previews) uses this, so a new optional texture
    /// field does not break every caller.
    pub fn vertex_coloured(
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        colors: Vec<[f32; 4]>,
        indices: Vec<u32>,
        roughness: f32,
        metallic: f32,
    ) -> Self {
        Self {
            positions,
            normals,
            colors,
            indices,
            roughness,
            metallic,
            uvs: Vec::new(),
            tangents: None,
            material: None,
        }
    }

    /// The part's surface: its material, or a plain one from its factors.
    pub fn surface(&self) -> PbrMaterial {
        match &self.material {
            Some(material) => material.clone(),
            None => PbrMaterial::plain(self.roughness, self.metallic),
        }
    }

    /// Check the material, the UV sets its textures read and the tangents a
    /// normal map needs.
    pub fn check_surface(&self) -> Result<(), String> {
        let count = self.positions.len();
        if let Some(set) = self.uvs.iter().position(|uvs| uvs.len() != count) {
            return Err(format!("UV set {set} does not have one pair per vertex"));
        }
        if !self
            .uvs
            .iter()
            .flatten()
            .flatten()
            .all(|value| value.is_finite())
        {
            return Err("UVs must be finite".into());
        }
        if let Some(tangents) = &self.tangents
            && (tangents.len() != count
                || !tangents.iter().flatten().all(|value| value.is_finite()))
        {
            return Err("tangents need one finite value per vertex".into());
        }
        let Some(material) = &self.material else {
            return Ok(());
        };
        material.validate()?;
        if material.roughness != self.roughness || material.metallic != self.metallic {
            return Err("roughness and metallic must equal the material's".into());
        }
        for (role, slot) in material.textures() {
            if slot.uv_set as usize >= self.uvs.len() {
                return Err(format!(
                    "the {role} texture reads UV set {}, which the part does not have",
                    slot.uv_set
                ));
            }
        }
        if material.normal_texture.is_some() && self.tangents.is_none() {
            return Err("a normal map needs tangents".into());
        }
        Ok(())
    }

    fn valid(&self) -> bool {
        let count = self.positions.len();
        count > 0
            && self.normals.len() == count
            && self.colors.len() == count
            && !self.indices.is_empty()
            && self.indices.len().is_multiple_of(3)
            && self.indices.iter().all(|&index| (index as usize) < count)
            && self
                .positions
                .iter()
                .chain(&self.normals)
                .flatten()
                .all(|value| value.is_finite())
            && self
                .colors
                .iter()
                .flatten()
                .all(|value| (0. ..=1.).contains(value))
            && (0. ..=1.).contains(&self.roughness)
            && (0. ..=1.).contains(&self.metallic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rendering::material::{ImageRef, TextureSlot};

    fn triangle() -> MeshPart {
        MeshPart::vertex_coloured(
            vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            vec![[0., 0., 1.]; 3],
            vec![[1.; 4]; 3],
            vec![0, 1, 2],
            0.5,
            0.,
        )
    }

    #[test]
    fn a_binding_names_its_format_by_extension_and_offsets_by_its_anchor() {
        assert_eq!(
            ModelFormat::of(Path::new("a/rifle.glb")),
            Ok(ModelFormat::Gltf)
        );
        assert_eq!(
            ModelFormat::of(Path::new("a/rifle.gltf")),
            Ok(ModelFormat::Gltf)
        );
        assert_eq!(
            ModelFormat::of(Path::new("a/rifle.preview.json")),
            Ok(ModelFormat::Preview)
        );
        for wrong in ["a/rifle.obj", "a/rifle"] {
            let reason = ModelFormat::of(Path::new(wrong)).unwrap_err();
            assert!(
                reason.contains(wrong) && reason.contains(".glb"),
                "{reason}"
            );
        }
        let binding: ModelBinding =
            serde_json::from_str(r#"{"asset":"m.glb","objects":["crate"]}"#).unwrap();
        assert_eq!(binding.offset([2., 4., 6.]), [0., -2., 0.]);
    }

    #[test]
    fn a_textured_part_needs_its_uv_set_and_tangents_for_a_normal_map() {
        let mut part = triangle();
        assert_eq!(part.surface(), PbrMaterial::plain(0.5, 0.));
        let mut material = PbrMaterial::plain(0.5, 0.);
        material.normal_texture = Some(TextureSlot {
            image: ImageRef::File {
                path: "n.png".into(),
            },
            uv_set: 1,
            transform: Default::default(),
            sampler: Default::default(),
        });
        part.material = Some(material);
        part.uvs = vec![vec![[0., 0.]; 3]];
        assert!(part.check_surface().unwrap_err().contains("UV set 1"));
        part.uvs.push(vec![[1., 1.]; 3]);
        assert!(part.check_surface().unwrap_err().contains("tangents"));
        part.tangents = Some(vec![[1., 0., 0., 1.]; 3]);
        part.check_surface().unwrap();
        part.roughness = 0.4;
        assert!(part.check_surface().unwrap_err().contains("roughness"));
        part.roughness = 0.5;
        part.uvs[0].pop();
        assert!(part.check_surface().unwrap_err().contains("UV set 0"));
    }
}

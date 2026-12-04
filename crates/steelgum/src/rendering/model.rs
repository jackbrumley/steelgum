//! Static triangle geometry baked from a game's visual assets.

use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
        Ok(model)
    }
}

impl MeshPart {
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

//! Checking the files a step script wrote before they enter the project:
//! models must load with `steelgum-model`, images must be PNGs of the size
//! the step promised.

use std::path::Path;

use serde::Serialize;
use steelgum::recipe::{FileFormat, FileUse};
use steelgum_platform::error_chain::ErrorChain;

/// What a checked output holds.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OutputFacts {
    Model {
        nodes: usize,
        meshes: usize,
        triangles: usize,
        materials: usize,
        /// Whether every primitive has a first UV map (`TEXCOORD_0`).
        uvs: bool,
    },
    Image {
        size: [u32; 2],
    },
}

/// Check one staged output against what the recipe said it would be.
pub(crate) fn check(file: &FileUse, staged: &Path) -> Result<OutputFacts, String> {
    match file.format {
        FileFormat::Model => model(staged),
        FileFormat::Image { size } => {
            let found = steelgum::materials::png_size(staged)?;
            match size {
                Some(expected) if expected != found => Err(format!(
                    "is {} × {} pixels; the recipe asks for {} × {}",
                    found[0], found[1], expected[0], expected[1]
                )),
                _ => Ok(OutputFacts::Image { size: found }),
            }
        }
    }
}

fn model(staged: &Path) -> Result<OutputFacts, String> {
    let model =
        steelgum_model::Model::load(staged).map_err(|error| ErrorChain(&error).to_string())?;
    let primitives: Vec<_> = model
        .meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .collect();
    let triangles = primitives
        .iter()
        .filter(|primitive| primitive.mode == "triangles")
        .map(|primitive| primitive.indices.len() / 3)
        .sum();
    if triangles == 0 {
        return Err("holds no triangles".into());
    }
    Ok(OutputFacts::Model {
        nodes: model.nodes.len(),
        meshes: model.meshes.len(),
        triangles,
        materials: model.materials.len(),
        uvs: primitives.iter().all(|primitive| {
            primitive
                .attributes
                .iter()
                .any(|attribute| attribute == "TEXCOORD_0")
        }),
    })
}

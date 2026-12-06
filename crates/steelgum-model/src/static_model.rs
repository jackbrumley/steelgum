//! The geometry a model asset draws as a fixed prop: a baked preview model,
//! or a glTF file's meshes at rest with their materials and textures.
//!
//! This is the one reader of a scene's model bindings
//! (`rendering.scenes[].preview_models`) and of any other asset drawn as
//! static geometry: the editor viewport, the Asset Studio and the game
//! runner all call [`read`], so a binding draws the same in each.

use std::path::{Path, PathBuf};

use steelgum::project::{ProjectError, resolve_project_path};
use steelgum::rendering::model::{ModelFormat, StaticModel};

use crate::skinning::{PosedPart, rest};
use crate::{Model, ModelError};

/// A model asset that could not be read, naming the asset.
#[derive(Debug, thiserror::Error)]
#[error("could not load model {}", asset.display())]
pub struct StaticModelError {
    /// The project-relative path the binding names.
    pub asset: PathBuf,
    #[source]
    pub reason: Box<StaticModelReason>,
}

#[derive(Debug, thiserror::Error)]
pub enum StaticModelReason {
    #[error("{0}")]
    Format(String),
    #[error(transparent)]
    Path(ProjectError),
    #[error("could not read the preview model")]
    Preview(#[source] std::io::Error),
    #[error(transparent)]
    Gltf(ModelError),
}

/// Read `asset`, a project-relative `.glb`, `.gltf` or preview model
/// `.json`, as static parts. A glTF file is posed at rest: skinned meshes
/// in their skeleton's rest pose, others where the file places them.
pub fn read(root: &Path, asset: &Path) -> Result<StaticModel, StaticModelError> {
    let failed = |reason| StaticModelError {
        asset: asset.to_owned(),
        reason: Box::new(reason),
    };
    let format =
        ModelFormat::of(asset).map_err(|reason| failed(StaticModelReason::Format(reason)))?;
    let path = resolve_project_path(root, asset)
        .map_err(|error| failed(StaticModelReason::Path(error)))?;
    match format {
        ModelFormat::Preview => {
            StaticModel::read(&path).map_err(|error| failed(StaticModelReason::Preview(error)))
        }
        ModelFormat::Gltf => {
            let parts = Model::load(&path)
                .and_then(|model| rest(&model))
                .map_err(|error| failed(StaticModelReason::Gltf(error)))?;
            Ok(StaticModel {
                parts: parts.iter().map(PosedPart::to_mesh_part).collect(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use steelgum_platform::error_chain::ErrorChain;

    const TRIANGLE: &str = r#"{"kind":"steelgum.preview-model","version":2,
        "uuid":"01900000-0000-7000-8000-0000000000b1","parts":[{"positions":[[0,0,0],[1,0,0],[0,1,0]],
        "normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],
        "indices":[0,1,2],"roughness":0.5}]}"#;

    fn project() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let models = folder.path().join("models");
        std::fs::create_dir_all(&models).unwrap();
        std::fs::write(models.join("crate.preview.json"), TRIANGLE).unwrap();
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/textured.glb"),
            models.join("textured.glb"),
        )
        .unwrap();
        std::fs::write(models.join("broken.glb"), b"glTF").unwrap();
        std::fs::write(models.join("crate.obj"), b"o crate").unwrap();
        folder
    }

    fn failure(root: &Path, asset: &str) -> String {
        let Err(error) = read(root, Path::new(asset)) else {
            panic!("{asset} should not load");
        };
        assert_eq!(error.asset, Path::new(asset));
        ErrorChain(&error).to_string()
    }

    #[test]
    fn a_preview_model_reads_its_parts() {
        let folder = project();
        let model = read(folder.path(), Path::new("models/crate.preview.json")).unwrap();
        assert_eq!(model.parts.len(), 1);
        assert_eq!(model.parts[0].indices, [0, 1, 2]);
    }

    #[test]
    fn a_gltf_model_reads_at_rest_with_its_textures() {
        let folder = project();
        let model = read(folder.path(), Path::new("models/textured.glb")).unwrap();
        assert!(!model.parts.is_empty());
        let textured = model.parts.iter().any(|part| {
            part.material
                .as_ref()
                .is_some_and(|material| material.textures().next().is_some())
        });
        assert!(textured, "the fixture's base colour texture survives");
        for part in &model.parts {
            part.check_surface().unwrap();
        }
    }

    #[test]
    fn a_missing_file_names_the_asset_and_the_reason() {
        let folder = project();
        let reason = failure(folder.path(), "models/gone.preview.json");
        assert!(reason.contains("models/gone.preview.json"), "{reason}");
        let reason = failure(folder.path(), "models/broken.glb");
        assert!(
            reason.contains("models/broken.glb") && reason.contains("glTF"),
            "{reason}"
        );
    }

    #[test]
    fn a_file_of_the_wrong_kind_is_refused_before_it_is_read() {
        let folder = project();
        let reason = failure(folder.path(), "models/crate.obj");
        assert!(
            reason.contains("models/crate.obj") && reason.contains(".gltf"),
            "{reason}"
        );
        let reason = failure(folder.path(), "../outside.glb");
        assert!(reason.contains("../outside.glb"), "{reason}");
    }
}

//! The project's models and animation clips, for the Animation panel's pickers.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use steelgum::animation::{CLIP_EXTENSION, ClipFile};
use steelgum_model::Model;
use steelgum_model::motion::{ground_height, ground_joints};
use steelgum_model::skinning::skin;

/// Folders that never hold game assets.
const SKIPPED: [&str; 3] = ["target", "node_modules", "dist"];
/// Stop scanning a project with more files than this.
const MAX_FILES: usize = 20_000;

/// A glTF model in the project.
#[derive(Clone, Debug)]
pub(in crate::editor) struct ModelEntry {
    /// Relative to the project.
    pub(in crate::editor) path: PathBuf,
    pub(in crate::editor) skinned: bool,
    /// Animation names and durations in seconds.
    pub(in crate::editor) animations: Vec<(String, f32)>,
    /// Joints resting near the ground, suggested for contacts and trails.
    pub(in crate::editor) ground_joints: Vec<String>,
    /// Why the model could not be read.
    pub(in crate::editor) error: Option<String>,
}

/// A `.clip.json` file in the project.
#[derive(Clone, Debug)]
pub(in crate::editor) struct ClipEntry {
    pub(in crate::editor) path: PathBuf,
    /// The model the clip names as its skeleton.
    pub(in crate::editor) skeleton: PathBuf,
    pub(in crate::editor) duration: f32,
}

#[derive(Clone, Debug, Default)]
pub(in crate::editor) struct Catalog {
    pub(in crate::editor) models: Vec<ModelEntry>,
    pub(in crate::editor) clips: Vec<ClipEntry>,
    /// Clip files that could not be read, with the reason.
    pub(in crate::editor) broken_clips: Vec<(PathBuf, String)>,
}

impl Catalog {
    /// Read every glTF model and clip file under `root`.
    pub(in crate::editor) fn scan(root: &Path) -> Result<Self> {
        let mut files = Vec::new();
        walk(root, root, &mut files)?;
        files.sort();
        let mut catalog = Self::default();
        for path in files {
            let name = path.to_string_lossy();
            if name.ends_with(CLIP_EXTENSION) {
                match ClipFile::read(&root.join(&path)) {
                    Ok(file) => catalog.clips.push(ClipEntry {
                        skeleton: file.skeleton,
                        duration: file.clip.duration,
                        path,
                    }),
                    Err(error) => catalog.broken_clips.push((path, error.to_string())),
                }
            } else if name.ends_with(".glb") || name.ends_with(".gltf") {
                catalog.models.push(model_entry(root, path));
            }
        }
        Ok(catalog)
    }

    pub(in crate::editor) fn model(&self, path: &Path) -> Option<&ModelEntry> {
        self.models.iter().find(|model| model.path == path)
    }

    /// Skinned models: the ones a clip can play on.
    pub(in crate::editor) fn skinned(&self) -> impl Iterator<Item = &ModelEntry> {
        self.models.iter().filter(|model| model.skinned)
    }

    /// The duration of a clip, from its file or its GLB animation.
    pub(in crate::editor) fn duration(&self, clip: &super::ClipChoice) -> Option<f32> {
        match clip {
            super::ClipChoice::File(path) => self
                .clips
                .iter()
                .find(|entry| entry.path == *path)
                .map(|entry| entry.duration),
            super::ClipChoice::Animation { asset, name } => self
                .model(asset)?
                .animations
                .iter()
                .find(|(animation, _)| animation == name)
                .map(|(_, duration)| *duration),
        }
    }
}

fn model_entry(root: &Path, path: PathBuf) -> ModelEntry {
    let mut entry = ModelEntry {
        path,
        skinned: false,
        animations: Vec::new(),
        ground_joints: Vec::new(),
        error: None,
    };
    let model = match Model::load(&root.join(&entry.path)) {
        Ok(model) => model,
        Err(error) => {
            entry.error = Some(error.to_string());
            return entry;
        }
    };
    entry.animations = model
        .animations
        .iter()
        .map(|animation| (animation.name.clone(), animation.duration()))
        .collect();
    entry.skinned = !model.skins.is_empty();
    if entry.skinned {
        match suggested_joints(&model) {
            Ok(joints) => entry.ground_joints = joints,
            Err(error) => entry.error = Some(error.to_string()),
        }
    }
    entry
}

fn suggested_joints(model: &Model) -> Result<Vec<String>> {
    let skeleton = model.skeleton()?;
    let rest = skeleton.world(&skeleton.rest_pose());
    let ground =
        ground_height(&skin(model, &skeleton, &rest)?).context("The model has no vertices")?;
    Ok(ground_joints(&skeleton, &rest, ground)
        .into_iter()
        .map(|index| skeleton.joints()[index].name.clone())
        .collect())
}

fn walk(root: &Path, folder: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    let entries = std::fs::read_dir(folder)
        .with_context(|| format!("Could not read {}", folder.display()))?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        let path = entry.path();
        if kind.is_dir() && !SKIPPED.contains(&name.as_ref()) {
            walk(root, &path, files)?;
        } else if kind.is_file()
            && (name.ends_with(".glb") || name.ends_with(".gltf") || name.ends_with(CLIP_EXTENSION))
        {
            anyhow::ensure!(
                files.len() < MAX_FILES,
                "The project has over {MAX_FILES} model and clip files"
            );
            files.push(path.strip_prefix(root)?.to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/steelgum-model/fixtures"
    );

    #[test]
    fn finds_skinned_models_their_animations_and_clip_files() -> Result<()> {
        let catalog = Catalog::scan(Path::new(FIXTURES))?;
        let column = catalog.model(Path::new("column.glb")).expect("column");
        assert!(column.skinned && column.error.is_none());
        assert_eq!(column.animations, [("Bend".to_owned(), 1.)]);
        assert_eq!(column.ground_joints, ["hips"]);
        let paths: Vec<&Path> = catalog
            .clips
            .iter()
            .map(|clip| clip.path.as_path())
            .collect();
        assert!(paths.contains(&Path::new("plant.clip.json")));
        assert!(paths.contains(&Path::new("column.clip.json")));
        assert!(catalog.skinned().count() >= 2);
        let plant = super::super::ClipChoice::File("plant.clip.json".into());
        assert_eq!(catalog.duration(&plant), Some(1.));
        Ok(())
    }
}

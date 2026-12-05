//! The project's models and animation clips, for the Asset Studio's browser and pickers.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use steelgum::animation::{CLIP_EXTENSION, ClipFile};
use steelgum_model::Model;
use steelgum_model::motion::{ground_height, ground_joints};
use steelgum_model::skinning::skin;

use crate::studio::live::ClipChoice;
use steelgum_platform::error_chain::ErrorChain;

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
    /// The skin's joint names, sorted. Two models with the same names share
    /// a skeleton, so a clip made for one plays on the other.
    pub(in crate::editor) joints: Vec<String>,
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

/// Which models the browser lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum ModelFilter {
    All,
    /// Models with a skin, which clips and layers bind to.
    Skinned,
    /// Models without a skin, such as props and items to attach.
    Rigid,
}

impl ModelFilter {
    pub(in crate::editor) const ALL: [Self; 3] = [Self::All, Self::Skinned, Self::Rigid];

    pub(in crate::editor) fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Skinned => "skinned",
            Self::Rigid => "rigid",
        }
    }

    pub(in crate::editor) fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|filter| filter.name() == name)
            .with_context(|| format!("Unknown filter {name}. Use all, skinned or rigid."))
    }

    fn admits(self, model: &ModelEntry) -> bool {
        match self {
            Self::All => true,
            Self::Skinned => model.skinned,
            Self::Rigid => !model.skinned && model.error.is_none(),
        }
    }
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
                    Err(error) => catalog
                        .broken_clips
                        .push((path, ErrorChain(&error).to_string())),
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

    /// The skinned models `base` can wear: each readable layer whose skin
    /// uses only joints the base's skeleton has, since a layer binds to the
    /// base by joint name.
    pub(in crate::editor) fn wearables_for<'a>(
        &'a self,
        base: &'a ModelEntry,
    ) -> impl Iterator<Item = &'a ModelEntry> + 'a {
        self.skinned()
            .filter(move |layer| layer.path != base.path && fits_skeleton(layer, base).is_ok())
    }

    /// The models a browser shows: those `filter` admits whose path
    /// contains `query`, ignoring case.
    pub(in crate::editor) fn browse<'a>(
        &'a self,
        filter: ModelFilter,
        query: &str,
    ) -> impl Iterator<Item = &'a ModelEntry> + 'a {
        let query = query.trim().to_lowercase();
        self.models.iter().filter(move |model| {
            filter.admits(model) && model.path.to_string_lossy().to_lowercase().contains(&query)
        })
    }

    /// Every clip that can play on `asset`: its own animations, then the
    /// animations of other models on the same skeleton, then the clip files
    /// whose skeleton model has the same joints. A model without a skin
    /// plays none.
    pub(in crate::editor) fn clips_for(&self, asset: &Path) -> Vec<ClipChoice> {
        let Some(entry) = self.model(asset).filter(|entry| entry.skinned) else {
            return Vec::new();
        };
        let animations = |model: &ModelEntry| {
            let path = model.path.clone();
            model
                .animations
                .iter()
                .map(move |(name, _)| ClipChoice::Animation {
                    asset: path.clone(),
                    name: name.clone(),
                })
                .collect::<Vec<_>>()
        };
        let mut clips = animations(entry);
        for other in self.skinned() {
            if other.path != entry.path && same_skeleton(other, entry) {
                clips.extend(animations(other));
            }
        }
        clips.extend(
            self.clips
                .iter()
                .filter(|clip| {
                    self.model(&clip.skeleton)
                        .is_some_and(|skeleton| same_skeleton(skeleton, entry))
                })
                .map(|clip| ClipChoice::File(clip.path.clone())),
        );
        clips
    }

    /// The duration of a clip, from its file or its GLB animation.
    pub(in crate::editor) fn duration(&self, clip: &ClipChoice) -> Option<f32> {
        match clip {
            ClipChoice::File(path) => self
                .clips
                .iter()
                .find(|entry| entry.path == *path)
                .map(|entry| entry.duration),
            ClipChoice::Animation { asset, name } => self
                .model(asset)?
                .animations
                .iter()
                .find(|(animation, _)| animation == name)
                .map(|(_, duration)| *duration),
        }
    }
}

/// Whether a clip made for `one` plays on `other`: both are skinned and
/// read, with the same joint names.
fn same_skeleton(one: &ModelEntry, other: &ModelEntry) -> bool {
    one.skinned
        && other.skinned
        && one.error.is_none()
        && other.error.is_none()
        && one.joints == other.joints
}

/// Whether `layer` can be worn on `base`: both are skinned and read, and
/// every joint the layer's skin uses is on the base. Otherwise the reason,
/// naming a few missing joints.
pub(in crate::editor) fn fits_skeleton(
    layer: &ModelEntry,
    base: &ModelEntry,
) -> std::result::Result<(), String> {
    for entry in [layer, base] {
        if let Some(problem) = &entry.error {
            return Err(format!(
                "{} could not be read: {problem}",
                entry.path.display()
            ));
        }
        if !entry.skinned {
            return Err(format!(
                "{} has no skin, so it cannot be worn as a layer. Attach it to a joint instead.",
                entry.path.display()
            ));
        }
    }
    let missing: Vec<&str> = layer
        .joints
        .iter()
        .filter(|joint| base.joints.binary_search(joint).is_err())
        .map(String::as_str)
        .collect();
    match missing.as_slice() {
        [] => Ok(()),
        _ => Err(format!(
            "{} uses {} joint(s) that {} does not have: {}{}",
            layer.path.display(),
            missing.len(),
            base.path.display(),
            missing[..missing.len().min(4)].join(", "),
            if missing.len() > 4 { ", …" } else { "" }
        )),
    }
}

fn model_entry(root: &Path, path: PathBuf) -> ModelEntry {
    let mut entry = ModelEntry {
        path,
        skinned: false,
        animations: Vec::new(),
        ground_joints: Vec::new(),
        joints: Vec::new(),
        error: None,
    };
    let model = match Model::load(&root.join(&entry.path)) {
        Ok(model) => model,
        Err(error) => {
            entry.error = Some(ErrorChain(&error).to_string());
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
        match skin_joints(&model) {
            Ok((joints, ground)) => {
                entry.joints = joints;
                entry.ground_joints = ground;
            }
            Err(error) => entry.error = Some(ErrorChain(error.as_ref()).to_string()),
        }
    }
    entry
}

/// The skin's joint names, sorted, and the joints resting near the ground.
fn skin_joints(model: &Model) -> Result<(Vec<String>, Vec<String>)> {
    let skeleton = model.skeleton()?;
    let mut names: Vec<String> = skeleton
        .joints()
        .iter()
        .map(|joint| joint.name.clone())
        .collect();
    names.sort();
    let rest = skeleton.world(&skeleton.rest_pose());
    let ground =
        ground_height(&skin(model, &skeleton, &rest)?).context("The model has no vertices")?;
    let ground = ground_joints(&skeleton, &rest, ground)
        .into_iter()
        .map(|index| skeleton.joints()[index].name.clone())
        .collect();
    Ok((names, ground))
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
        let plant = ClipChoice::File("plant.clip.json".into());
        assert_eq!(catalog.duration(&plant), Some(1.));
        Ok(())
    }

    #[test]
    fn filters_and_searches_models_and_lists_clips_for_one() -> Result<()> {
        let catalog = Catalog::scan(Path::new(FIXTURES))?;
        let skinned: Vec<&Path> = catalog
            .browse(ModelFilter::Skinned, "")
            .map(|model| model.path.as_path())
            .collect();
        assert!(skinned.contains(&Path::new("column.glb")));
        assert!(
            catalog
                .browse(ModelFilter::Rigid, "")
                .all(|model| !model.skinned)
        );
        let found: Vec<&Path> = catalog
            .browse(ModelFilter::All, " SLEEVE ")
            .map(|model| model.path.as_path())
            .collect();
        assert_eq!(found, [Path::new("sleeve.glb")]);
        assert_eq!(catalog.browse(ModelFilter::All, "nothing-here").count(), 0);
        let clips = catalog.clips_for(Path::new("column.glb"));
        assert_eq!(
            clips[0],
            ClipChoice::Animation {
                asset: "column.glb".into(),
                name: "Bend".into()
            }
        );
        assert!(clips.contains(&ClipChoice::File("plant.clip.json".into())));
        // Every model sharing column.glb's joints offers its animations too,
        // and a model without a skin plays nothing.
        let column = catalog.model(Path::new("column.glb")).unwrap();
        for other in catalog
            .skinned()
            .filter(|other| other.joints == column.joints)
        {
            for (name, _) in &other.animations {
                assert!(clips.contains(&ClipChoice::Animation {
                    asset: other.path.clone(),
                    name: name.clone(),
                }));
            }
        }
        for rigid in catalog.browse(ModelFilter::Rigid, "") {
            assert!(catalog.clips_for(&rigid.path).is_empty());
        }
        assert!(catalog.clips_for(Path::new("missing.glb")).is_empty());
        assert_eq!(ModelFilter::parse("rigid")?, ModelFilter::Rigid);
        assert!(
            catalog
                .wearables_for(column)
                .all(|layer| layer.path != column.path)
        );
        assert!(ModelFilter::parse("props").is_err());
        Ok(())
    }

    fn skinned(path: &str, joints: &[&str]) -> ModelEntry {
        let mut joints: Vec<String> = joints.iter().map(|joint| (*joint).to_owned()).collect();
        joints.sort();
        ModelEntry {
            path: path.into(),
            skinned: true,
            animations: Vec::new(),
            ground_joints: Vec::new(),
            joints,
            error: None,
        }
    }

    #[test]
    fn layers_fit_a_base_with_every_joint_they_use() {
        let body = skinned("body.glb", &["hips", "spine", "hand_r", "foot_l"]);
        let shirt = skinned("shirt.glb", &["hips", "spine"]);
        let wolf = skinned("wolf.glb", &["hips", "tail_1", "tail_2"]);
        let mut broken = skinned("broken.glb", &["hips"]);
        broken.error = Some("bad skin".into());
        assert_eq!(fits_skeleton(&shirt, &body), Ok(()));
        let refusal = fits_skeleton(&wolf, &body).unwrap_err();
        assert!(refusal.contains("tail_1, tail_2"), "{refusal}");
        assert!(fits_skeleton(&broken, &body).is_err());
        assert!(fits_skeleton(&body, &shirt).is_err());
        let catalog = Catalog {
            models: vec![body.clone(), shirt, wolf, broken],
            ..Catalog::default()
        };
        let worn: Vec<&Path> = catalog
            .wearables_for(&body)
            .map(|layer| layer.path.as_path())
            .collect();
        assert_eq!(worn, [Path::new("shirt.glb")]);
    }
}

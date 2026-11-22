//! Create a scene file without replacing a working tree's existing files.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use thiserror::Error;

use crate::{Behavior, Scene, SceneError, SceneObject, scene_links};

const SCENES: &str = "scenes";

#[derive(Debug, Error)]
pub enum CreateSceneError {
    #[error("Choose a scene name that produces a valid filename.")]
    InvalidName,
    #[error("A file already exists at {0}. Choose another scene name.")]
    Exists(PathBuf),
    #[error("The scene changed on disk. Refresh the scene before duplicating it.")]
    Stale,
    #[error("The scenes folder must be a directory inside the project.")]
    InvalidDirectory,
    #[error("Could not create the scene at {path}: {source}")]
    Access { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Source(#[from] scene_links::LinkError),
    #[error(transparent)]
    Serialize(#[from] SceneError),
}

/// Predict the project-relative JSON file for a scene name.
pub fn scene_path(name: &str) -> Result<PathBuf, CreateSceneError> {
    let stem = name
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|part| !part.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join("-");
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.starts_with("COM") || upper.starts_with("LPT"))
            && matches!(
                upper.get(3..),
                Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            );
    if stem.is_empty() || stem.len() > 120 || reserved {
        return Err(CreateSceneError::InvalidName);
    }
    Ok(Path::new(SCENES).join(format!("{stem}.json")))
}

pub enum SceneSeed<'a> {
    New,
    Duplicate { source: &'a Path, expected: &'a str },
}

/// Publish a new scene, or copy a reviewed scene's objects and local IDs.
/// Self-referencing exits in the copy follow the new file.
pub fn create_scene(
    root: &Path,
    name: &str,
    seed: SceneSeed<'_>,
) -> Result<PathBuf, CreateSceneError> {
    let relative = scene_path(name)?;
    let requested = root.join(&relative);
    let access = |source| CreateSceneError::Access {
        path: requested.clone(),
        source,
    };
    let root = root.canonicalize().map_err(access)?;
    let text = match seed {
        SceneSeed::New => {
            let mut scene = Scene::empty();
            scene.objects_mut().push(SceneObject {
                id: "player-start".into(),
                name: Some("Player start".into()),
                center: [0., 0.09, 0.],
                size: [0.6, 0.18, 0.6],
                color: [240, 204, 107],
                solid: false,
                rotation: None,
                behavior: None,
                properties: std::collections::BTreeMap::new(),
                material: None,
            });
            format!("{}\n", scene.to_json()?)
        }
        SceneSeed::Duplicate { source, expected } => {
            let mut file = scene_links::read_scene(&root, source)?;
            if file.text != expected {
                return Err(CreateSceneError::Stale);
            }
            let mut remapped = false;
            for object in file.scene.objects_mut() {
                if let Some(Behavior::EnterScene { scene, .. }) = &mut object.behavior {
                    if scene == source {
                        *scene = relative.clone();
                        remapped = true;
                    }
                }
            }
            if remapped {
                format!("{}\n", file.scene.to_json()?)
            } else {
                file.text
            }
        }
    };

    let folder = root.join(SCENES);
    match fs::create_dir(&folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(access(error)),
    }
    if !fs::symlink_metadata(&folder).map_err(access)?.is_dir()
        || folder.canonicalize().map_err(access)? != folder
    {
        return Err(CreateSceneError::InvalidDirectory);
    }
    let destination = root.join(&relative);
    let mut staged = NamedTempFile::new_in(&folder).map_err(access)?;
    staged.write_all(text.as_bytes()).map_err(access)?;
    staged.as_file().sync_all().map_err(access)?;
    if folder.canonicalize().map_err(access)? != folder {
        return Err(CreateSceneError::InvalidDirectory);
    }
    staged.persist_noclobber(destination).map_err(|error| {
        if error.error.kind() == io::ErrorKind::AlreadyExists {
            CreateSceneError::Exists(relative.clone())
        } else {
            access(error.error)
        }
    })?;
    Ok(relative)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_an_arrival_and_preserves_existing_and_stale_files() -> Result<(), CreateSceneError> {
        let worktree = tempfile::tempdir().unwrap();
        let root = worktree.path();
        let path = create_scene(root, "Practice Room", SceneSeed::New)?;
        assert_eq!(path, Path::new("scenes/practice-room.json"));
        let scene = scene_links::read_scene(root, &path)?;
        assert!(scene_links::arrival(&scene.scene, "player-start").is_ok());
        assert!(matches!(
            create_scene(root, "Practice Room", SceneSeed::New),
            Err(CreateSceneError::Exists(_))
        ));
        assert!(matches!(
            create_scene(
                root,
                "Stale",
                SceneSeed::Duplicate {
                    source: &path,
                    expected: ""
                }
            ),
            Err(CreateSceneError::Stale)
        ));
        assert_eq!(fs::read_to_string(root.join(path)).unwrap(), scene.text);
        assert!(!root.join("scenes/stale.json").exists());
        assert!(scene_path("NUL").is_err());
        Ok(())
    }

    #[test]
    fn duplicates_self_links_and_can_link_to_copy_from_original()
    -> Result<(), Box<dyn std::error::Error>> {
        let worktree = tempfile::tempdir()?;
        let root = worktree.path();
        let start = create_scene(root, "First Room", SceneSeed::New)?;
        let mut scene = scene_links::read_scene(root, &start)?.scene;
        let mut exit = scene.objects()[0].clone();
        exit.id = "exit".into();
        exit.behavior = Some(Behavior::EnterScene {
            scene: start.clone(),
            arrival: "player-start".into(),
        });
        scene.objects_mut().push(exit);
        let text = scene.to_json()?;
        fs::write(root.join(&start), &text)?;
        let copy = create_scene(
            root,
            "Second Room",
            SceneSeed::Duplicate {
                source: &start,
                expected: &text,
            },
        )?;
        let linked = scene_links::LinkedScenes::load(root, &copy)?;
        assert_eq!(linked.iter().count(), 1);
        let mut properties =
            crate::scene_edit::ObjectProperties::from(scene.object("exit").unwrap());
        properties.behavior = Some(Behavior::EnterScene {
            scene: copy,
            arrival: "player-start".into(),
        });
        let receipt = crate::scene_edit::apply_scene_edit(
            root,
            &start,
            &text,
            crate::scene_edit::SceneEdit::Properties {
                id: "exit".into(),
                properties,
            },
        )?;
        assert_eq!(
            scene_links::LinkedScenes::load(root, &start)?
                .iter()
                .count(),
            2
        );
        crate::scene_edit::restore_scene(root, &start, &receipt.after, &receipt.before)?;
        assert_eq!(
            scene_links::LinkedScenes::load(root, &start)?
                .iter()
                .count(),
            1
        );
        Ok(())
    }
}

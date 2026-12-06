//! The project's scene files and the UUID inside each one.
//!
//! Scenes live in the starting scene's file, every JSON file under
//! `scenes/`, and scene files beside the starting scene. A scene exit names
//! its destination by UUID, and running games still load scenes by path, so
//! [`SceneDirectory`] turns a scene UUID into its path.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::identity::Uuid;
use crate::project::{ProjectManifest, validate_relative};
use crate::scene_links::LinkError;

/// The folder every project keeps its scenes in.
pub const SCENE_FOLDER: &str = "scenes";

/// Every scene UUID in a project with the file that holds it.
#[derive(Clone, Debug, Default)]
pub struct SceneDirectory {
    paths: BTreeMap<Uuid, PathBuf>,
}

impl SceneDirectory {
    /// Read the UUID of every scene file: those [`scene_paths`] finds from
    /// `seeds` and the project's starting scene. A file that is not a
    /// current scene is left out; loading it reports why.
    pub fn load(root: &Path, seeds: &[PathBuf]) -> Result<Self, LinkError> {
        let mut seeds = seeds.to_vec();
        if let Some(manifest) = ProjectManifest::discover(root)? {
            seeds.push(manifest.scene);
        }
        let mut directory = Self::default();
        for path in scene_paths(root, &seeds)? {
            let Ok(text) = std::fs::read_to_string(root.join(&path)) else {
                continue;
            };
            if let Some(uuid) = stored_uuid(&text) {
                directory.insert(uuid, path)?;
            }
        }
        Ok(directory)
    }

    /// A directory of scenes a caller already holds, by path and text.
    pub fn from_texts<'a>(
        scenes: impl IntoIterator<Item = (&'a Path, &'a str)>,
    ) -> Result<Self, LinkError> {
        let mut directory = Self::default();
        for (path, text) in scenes {
            if let Some(uuid) = stored_uuid(text) {
                directory.insert(uuid, path.to_owned())?;
            }
        }
        Ok(directory)
    }

    fn insert(&mut self, uuid: Uuid, path: PathBuf) -> Result<(), LinkError> {
        match self.paths.get(&uuid) {
            Some(first) if *first != path => Err(LinkError::DuplicateScene {
                uuid,
                first: first.clone(),
                second: path,
            }),
            _ => {
                self.paths.insert(uuid, path);
                Ok(())
            }
        }
    }

    pub fn path(&self, uuid: Uuid) -> Option<&Path> {
        self.paths.get(&uuid).map(PathBuf::as_path)
    }

    /// The file of the scene with this UUID.
    pub fn resolve(&self, uuid: Uuid) -> Result<&Path, LinkError> {
        self.path(uuid).ok_or(LinkError::UnknownScene(uuid))
    }

    /// The UUID of the scene at `path`.
    pub fn uuid(&self, path: &Path) -> Option<Uuid> {
        self.paths
            .iter()
            .find(|(_, stored)| *stored == path)
            .map(|(uuid, _)| *uuid)
    }

    /// The scene's path, or its UUID when no file has it, for messages.
    pub fn describe(&self, uuid: Uuid) -> String {
        self.path(uuid)
            .map_or_else(|| uuid.to_string(), |path| path.display().to_string())
    }
}

/// The UUID a current scene file stores, read without the rest.
fn stored_uuid(text: &str) -> Option<Uuid> {
    #[derive(Deserialize)]
    struct Identity {
        kind: Option<Value>,
        uuid: Option<Uuid>,
    }
    let identity: Identity = serde_json::from_str(text).ok()?;
    let kind = identity.kind?;
    (kind.as_str() == Some(crate::scene_identity::kind_id()))
        .then_some(identity.uuid)
        .flatten()
}

/// The seeds, every JSON file under `scenes/`, and scene files beside each
/// seed when it lives elsewhere.
///
/// Files under `scenes/` are all listed, so a scene a newer engine wrote is
/// reported rather than skipped. Elsewhere only files with an `objects` list
/// count, because that folder may hold other JSON.
pub fn scene_paths(root: &Path, seeds: &[PathBuf]) -> Result<Vec<PathBuf>, LinkError> {
    let seeds: Vec<&PathBuf> = seeds
        .iter()
        .filter(|path| validate_relative(path).is_ok())
        .collect();
    let mut paths: Vec<PathBuf> = seeds.iter().map(|path| (*path).clone()).collect();
    let mut folders = vec![(PathBuf::from(SCENE_FOLDER), true)];
    for folder in seeds
        .iter()
        .filter_map(|seed| seed.parent())
        .filter(|folder| !folder.starts_with(SCENE_FOLDER))
    {
        if !folders.iter().any(|(listed, _)| listed == folder) {
            folders.push((folder.to_owned(), false));
        }
    }
    let unreadable = |folder: &Path, source: std::io::Error| LinkError::List {
        folder: folder.to_owned(),
        source,
    };
    let resolved_root = root
        .canonicalize()
        .map_err(|error| unreadable(Path::new(""), error))?;
    while let Some((folder, all_json)) = folders.pop() {
        let absolute = root.join(&folder);
        if !absolute.is_dir() {
            continue;
        }
        let inside = absolute
            .canonicalize()
            .map_err(|error| unreadable(&folder, error))?
            .starts_with(&resolved_root);
        if !inside {
            continue;
        }
        let entries = absolute
            .read_dir()
            .map_err(|error| unreadable(&folder, error))?;
        for entry in entries {
            let entry = entry.map_err(|error| unreadable(&folder, error))?;
            let kind = entry
                .file_type()
                .map_err(|error| unreadable(&folder, error))?;
            let path = folder.join(entry.file_name());
            if kind.is_dir() && all_json {
                folders.push((path, true));
            } else if kind.is_file()
                && path.extension().is_some_and(|value| value == "json")
                && (all_json || has_objects(&entry.path()))
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

fn has_objects(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| crate::json_text::parse_value(text.as_bytes()).ok())
        .is_some_and(|value| value.get("objects").is_some_and(Value::is_array))
}

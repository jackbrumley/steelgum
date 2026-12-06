//! The project's scene files and the UUID inside each one.
//!
//! Every scene lives under `scenes/`, and only there: discovery lists that
//! folder alone, and a scene path anywhere else is refused with the command
//! that moves it. A scene exit names its destination by UUID, and running
//! games still load scenes by path, so [`SceneDirectory`] turns a scene UUID
//! into its path.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::identity::Uuid;
use crate::project::validate_relative;
use crate::scene_links::LinkError;

/// The folder every project keeps its scenes in.
pub const SCENE_FOLDER: &str = "scenes";

/// Every scene UUID in a project with the file that holds it.
#[derive(Clone, Debug, Default)]
pub struct SceneDirectory {
    paths: BTreeMap<Uuid, PathBuf>,
}

impl SceneDirectory {
    /// Read the UUID of every scene file under `scenes/`. A file that is
    /// not a current scene is left out; loading it reports why.
    pub fn load(root: &Path) -> Result<Self, LinkError> {
        let mut directory = Self::default();
        for path in scene_paths(root)? {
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

    /// The file of the starting scene, `uuid` from `steelgum.json`.
    pub fn starting_scene(&self, uuid: Uuid) -> Result<&Path, LinkError> {
        self.path(uuid).ok_or(LinkError::UnknownStartingScene(uuid))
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

/// The project-relative file of the scene with this UUID, for a caller
/// that needs one scene: [`SceneDirectory::load`] then
/// [`SceneDirectory::resolve`]. A caller that resolves several scenes loads
/// the directory once instead.
pub fn scene_file(root: &Path, uuid: Uuid) -> Result<PathBuf, LinkError> {
    SceneDirectory::load(root)?
        .resolve(uuid)
        .map(Path::to_path_buf)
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

/// Refuse a scene path outside `scenes/`: scenes live there and nowhere else.
pub fn require_scene_folder(path: &Path) -> Result<(), LinkError> {
    if path.starts_with(SCENE_FOLDER) && validate_relative(path).is_ok() {
        Ok(())
    } else {
        Err(LinkError::OutsideSceneFolder {
            path: path.to_owned(),
        })
    }
}

/// Every JSON file under `scenes/`, in path order.
///
/// Every file is listed, so a scene a newer engine wrote is reported rather
/// than skipped.
pub fn scene_paths(root: &Path) -> Result<Vec<PathBuf>, LinkError> {
    let unreadable = |folder: &Path, source: std::io::Error| LinkError::List {
        folder: folder.to_owned(),
        source,
    };
    let resolved_root = root
        .canonicalize()
        .map_err(|error| unreadable(Path::new(""), error))?;
    let mut paths = Vec::new();
    let mut folders = vec![PathBuf::from(SCENE_FOLDER)];
    while let Some(folder) = folders.pop() {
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
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|value| value == "json") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_scenes_in_nested_folders_and_ignores_scene_files_elsewhere() {
        let root = tempfile::tempdir().unwrap();
        let empty = r#"{"version":1,"objects":[]}"#;
        for path in [
            "scenes/room.json",
            "scenes/levels/hall.json",
            "scenes/levels/deep/cellar.json",
            "room.json",
            "levels/yard.json",
        ] {
            let file = root.path().join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, crate::scene_fixture::upgrade(empty, path)).unwrap();
        }
        std::fs::write(root.path().join("scenes/notes.txt"), "not JSON").unwrap();
        assert_eq!(
            scene_paths(root.path()).unwrap(),
            [
                PathBuf::from("scenes/levels/deep/cellar.json"),
                PathBuf::from("scenes/levels/hall.json"),
                PathBuf::from("scenes/room.json"),
            ]
        );
        let directory = SceneDirectory::load(root.path()).unwrap();
        for path in [
            "scenes/room.json",
            "scenes/levels/hall.json",
            "scenes/levels/deep/cellar.json",
        ] {
            let uuid = crate::scene_fixture::scene(path);
            assert_eq!(directory.path(uuid), Some(Path::new(path)));
        }
        for elsewhere in ["room.json", "levels/yard.json"] {
            let uuid = crate::scene_fixture::scene(elsewhere);
            assert!(
                directory.path(uuid).is_none(),
                "{elsewhere} is outside scenes/"
            );
        }
    }

    #[test]
    fn a_scene_uuid_names_its_file_and_an_unknown_one_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let path = "scenes/levels/hall.json";
        let file = root.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let empty = r#"{"version":1,"objects":[]}"#;
        std::fs::write(file, crate::scene_fixture::upgrade(empty, path)).unwrap();
        let hall = crate::scene_fixture::scene(path);
        assert_eq!(scene_file(root.path(), hall).unwrap(), Path::new(path));
        let unknown = crate::scene_fixture::scene("scenes/none.json");
        assert!(matches!(
            scene_file(root.path(), unknown),
            Err(LinkError::UnknownScene(uuid)) if uuid == unknown
        ));
    }

    #[test]
    fn a_project_without_a_scene_folder_has_no_scenes() {
        let root = tempfile::tempdir().unwrap();
        assert!(scene_paths(root.path()).unwrap().is_empty());
    }
}

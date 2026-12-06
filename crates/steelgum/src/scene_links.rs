//! Load and validate the exact authored scene files reachable in a play session.
//!
//! A scene exit names its destination scene by the UUID inside that file.
//! [`SceneDirectory`] finds the file a UUID names among the project's scene
//! files.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::identity::Uuid;
pub use crate::scene_directory::{SceneDirectory, scene_paths};
use crate::{
    Behavior, Scene, SceneError, SceneObject,
    project::{ProjectError, resolve_project_path},
};

#[derive(Debug, Error)]
pub enum LinkError {
    #[error(transparent)]
    Path(#[from] ProjectError),
    #[error("could not read scene {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not list the scene folder {folder}")]
    List { folder: PathBuf, source: io::Error },
    #[error("invalid scene {path}")]
    Parse { path: PathBuf, source: SceneError },
    #[error("exit {exit:?} in {source_scene} points to scene {destination}")]
    Destination {
        source_scene: PathBuf,
        exit: String,
        destination: String,
        #[source]
        cause: Box<LinkError>,
    },
    #[error("no scene file in the project has the UUID {0}")]
    UnknownScene(Uuid),
    #[error(
        "steelgum.json starts in the scene {0}, but no scene file under scenes/ has that UUID. Set the starting scene to a scene of the project"
    )]
    UnknownStartingScene(Uuid),
    #[error(
        "{first} and {second} both have the scene UUID {uuid}; a copied scene needs its own UUIDs"
    )]
    DuplicateScene {
        uuid: Uuid,
        first: PathBuf,
        second: PathBuf,
    },
    #[error("arrival {0} must name a pass-through object without behavior in its scene")]
    Arrival(Uuid),
    #[error(
        "{path} is not under scenes/, where every scene file lives. Run `steelgum --upgrade-project` to move the project's scenes there"
    )]
    OutsideSceneFolder { path: PathBuf },
}

pub struct SceneFile {
    pub scene: Scene,
    pub text: String,
}

pub fn read_scene(root: &Path, path: &Path) -> Result<SceneFile, LinkError> {
    crate::scene_directory::require_scene_folder(path)?;
    let path = resolve_project_path(root, path)?;
    let text = std::fs::read_to_string(&path).map_err(|source| LinkError::Read {
        path: path.clone(),
        source,
    })?;
    let scene = Scene::from_json(&text).map_err(|source| LinkError::Parse { path, source })?;
    Ok(SceneFile { scene, text })
}

/// An object without behavior that does not block movement is eligible as
/// a named arrival marker.
pub fn is_arrival(object: &SceneObject) -> bool {
    !object.blocks.contains(crate::CollisionLayer::Movement) && object.behavior.is_none()
}

/// The arrival object with this UUID.
pub fn arrival(scene: &Scene, uuid: Uuid) -> Result<&SceneObject, LinkError> {
    scene
        .object_by_uuid(uuid)
        .filter(|object| is_arrival(object))
        .ok_or(LinkError::Arrival(uuid))
}

/// Check a scene exit: its destination is a project scene, the scene being
/// edited when it names itself, and its arrival is a valid marker there.
pub fn check_exit(
    root: &Path,
    here: &Scene,
    destination: Uuid,
    arrival_uuid: Uuid,
) -> Result<(), LinkError> {
    if destination == here.uuid() {
        return arrival(here, arrival_uuid).map(drop);
    }
    let directory = SceneDirectory::load(root)?;
    let file = read_scene(root, directory.resolve(destination)?)?;
    arrival(&file.scene, arrival_uuid).map(drop)
}

pub struct LinkedScenes {
    scenes: BTreeMap<PathBuf, SceneFile>,
}

impl LinkedScenes {
    /// Load `start` and every scene its exits lead to, and check that each
    /// exit names a valid arrival in its destination.
    pub fn load(root: &Path, start: &Path) -> Result<Self, LinkError> {
        let seeds = [start.to_owned()];
        let directory = SceneDirectory::load(root)?;
        walk(&seeds, &directory, true, |path| read_scene(root, path)).map(|scenes| Self { scenes })
    }

    /// Load `seeds` and every scene their exits lead to, as a play session
    /// can reach them. Arrivals are not checked, so a broken arrival does not
    /// hide which scenes exist.
    pub fn reachable(root: &Path, seeds: &[PathBuf]) -> Result<Self, LinkError> {
        let directory = SceneDirectory::load(root)?;
        Self::reachable_with(seeds, &directory, |path| read_scene(root, path))
    }

    /// [`Self::reachable`] with scenes from `load`, such as files a caller
    /// already holds in memory.
    pub fn reachable_with(
        seeds: &[PathBuf],
        directory: &SceneDirectory,
        load: impl FnMut(&Path) -> Result<SceneFile, LinkError>,
    ) -> Result<Self, LinkError> {
        walk(seeds, directory, false, load).map(|scenes| Self { scenes })
    }

    pub fn get(&self, path: &Path) -> Option<&SceneFile> {
        self.scenes.get(path)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Path, &SceneFile)> {
        self.scenes
            .iter()
            .map(|(path, scene)| (path.as_path(), scene))
    }
}

fn walk(
    seeds: &[PathBuf],
    directory: &SceneDirectory,
    check_arrivals: bool,
    mut load: impl FnMut(&Path) -> Result<SceneFile, LinkError>,
) -> Result<BTreeMap<PathBuf, SceneFile>, LinkError> {
    let mut scenes = BTreeMap::new();
    for seed in seeds {
        if !scenes.contains_key(seed) {
            scenes.insert(seed.clone(), load(seed)?);
        }
    }
    let mut pending: Vec<PathBuf> = scenes.keys().cloned().collect();
    while let Some(source) = pending.pop() {
        let exits = scenes[&source]
            .scene
            .objects()
            .iter()
            .filter_map(|object| {
                let Some(Behavior::EnterScene { scene, arrival }) = &object.behavior else {
                    return None;
                };
                Some((object.id.clone(), *scene, *arrival))
            })
            .collect::<Vec<_>>();
        for (exit, destination, uuid) in exits {
            let invalid = |cause| LinkError::Destination {
                source_scene: source.clone(),
                exit: exit.clone(),
                destination: directory.describe(destination),
                cause: Box::new(cause),
            };
            let path = directory.resolve(destination).map_err(invalid)?.to_owned();
            let target = match scenes.entry(path.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let file = match load(&path) {
                        Ok(file) => file,
                        Err(error) => return Err(invalid(error)),
                    };
                    pending.push(path.clone());
                    entry.insert(file)
                }
            };
            if check_arrivals {
                arrival(&target.scene, uuid).map_err(invalid)?;
            }
        }
    }
    Ok(scenes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_cyclic_links_and_reports_missing_arrivals()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        std::fs::create_dir(root.path().join("scenes"))?;
        let room = |next: &str, arrival: &str| {
            format!(
                r#"{{"version":1,"objects":[
            {{"id":"entry","center":[0,0,0],"size":[1,1,1],"color":[0,0,0],"solid":false}},
            {{"id":"exit","center":[2,0,0],"size":[1,1,1],"color":[0,0,0],"solid":false,
            "behavior":{{"kind":"enter_scene","scene":"{next}","arrival":"{arrival}"}}}}
            ]}}"#
            )
        };
        let write = |path: &str, text: String| {
            std::fs::write(
                root.path().join(path),
                crate::scene_fixture::upgrade(&text, path),
            )
        };
        write("scenes/a.json", room("scenes/b.json", "entry"))?;
        write("scenes/b.json", room("scenes/a.json", "entry"))?;
        let level = LinkedScenes::load(root.path(), Path::new("scenes/a.json"))?;
        assert_eq!(level.iter().count(), 2);
        write("scenes/b.json", room("scenes/a.json", "missing"))?;
        let error = LinkedScenes::load(root.path(), Path::new("scenes/a.json"))
            .err()
            .unwrap();
        let missing = crate::scene_fixture::object("scenes/a.json", "missing").to_string();
        let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
        assert!(message.contains(&missing), "{message}");
        Ok(())
    }

    #[test]
    fn reading_a_scene_outside_the_scene_folder_names_the_upgrade() {
        let root = tempfile::tempdir().unwrap();
        let scene = crate::scene_fixture::upgrade(r#"{"version":1,"objects":[]}"#, "room.json");
        std::fs::write(root.path().join("room.json"), &scene).unwrap();
        std::fs::create_dir(root.path().join("scenes")).unwrap();
        std::fs::write(root.path().join("scenes/room.json"), &scene).unwrap();
        assert!(read_scene(root.path(), Path::new("scenes/room.json")).is_ok());
        for outside in ["room.json", "levels/room.json", "scenes/../room.json"] {
            let error = read_scene(root.path(), Path::new(outside))
                .err()
                .expect("a scene outside scenes/ is refused");
            assert!(
                matches!(&error, LinkError::OutsideSceneFolder { path } if path == Path::new(outside)),
                "{error}"
            );
            let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
            assert!(message.contains(crate::kinds::UPGRADE_COMMAND), "{message}");
        }
    }
}

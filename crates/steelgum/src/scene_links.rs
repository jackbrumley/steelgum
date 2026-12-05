//! Load and validate the exact authored scene files reachable in a play session.
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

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
    #[error("invalid scene {path}")]
    Parse { path: PathBuf, source: SceneError },
    #[error("exit {exit:?} in {source_scene} points to {destination}")]
    Destination {
        source_scene: PathBuf,
        exit: String,
        destination: PathBuf,
        #[source]
        cause: Box<LinkError>,
    },
    #[error("arrival {0:?} must name a pass-through object without behavior")]
    Arrival(String),
}

pub struct SceneFile {
    pub scene: Scene,
    pub text: String,
}

pub fn read_scene(root: &Path, path: &Path) -> Result<SceneFile, LinkError> {
    let path = resolve_project_path(root, path)?;
    let text = std::fs::read_to_string(&path).map_err(|source| LinkError::Read {
        path: path.clone(),
        source,
    })?;
    let scene = Scene::from_json(&text).map_err(|source| LinkError::Parse { path, source })?;
    Ok(SceneFile { scene, text })
}

/// A non-solid object without behavior is eligible as a named arrival marker.
pub fn is_arrival(object: &SceneObject) -> bool {
    !object.solid && object.behavior.is_none()
}

pub fn arrival<'a>(scene: &'a Scene, id: &str) -> Result<&'a SceneObject, LinkError> {
    scene
        .object(id)
        .filter(|object| is_arrival(object))
        .ok_or_else(|| LinkError::Arrival(id.to_owned()))
}

pub struct LinkedScenes {
    scenes: BTreeMap<PathBuf, SceneFile>,
}

impl LinkedScenes {
    /// Load `start` and every scene its exits lead to, and check that each
    /// exit names a valid arrival in its destination.
    pub fn load(root: &Path, start: &Path) -> Result<Self, LinkError> {
        walk(&[start.to_owned()], true, |path| read_scene(root, path)).map(|scenes| Self { scenes })
    }

    /// Load `seeds` and every scene their exits lead to, as a play session
    /// can reach them. Arrivals are not checked, so a broken arrival does not
    /// hide which scenes exist.
    pub fn reachable(root: &Path, seeds: &[PathBuf]) -> Result<Self, LinkError> {
        Self::reachable_with(seeds, |path| read_scene(root, path))
    }

    /// [`Self::reachable`] with scenes from `load`, such as files a caller
    /// already holds in memory.
    pub fn reachable_with(
        seeds: &[PathBuf],
        load: impl FnMut(&Path) -> Result<SceneFile, LinkError>,
    ) -> Result<Self, LinkError> {
        walk(seeds, false, load).map(|scenes| Self { scenes })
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
                Some((object.id.clone(), scene.clone(), arrival.clone()))
            })
            .collect::<Vec<_>>();
        for (exit, path, id) in exits {
            let invalid = |cause| LinkError::Destination {
                source_scene: source.clone(),
                exit,
                destination: path.clone(),
                cause: Box::new(cause),
            };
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
                arrival(&target.scene, &id).map_err(invalid)?;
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
        let room = |next: &str, arrival: &str| {
            format!(
                r#"{{"version":1,"objects":[
            {{"id":"entry","center":[0,0,0],"size":[1,1,1],"color":[0,0,0],"solid":false}},
            {{"id":"exit","center":[2,0,0],"size":[1,1,1],"color":[0,0,0],"solid":false,
            "behavior":{{"kind":"enter_scene","scene":"{next}","arrival":"{arrival}"}}}}
            ]}}"#
            )
        };
        std::fs::write(root.path().join("a.json"), room("b.json", "entry"))?;
        std::fs::write(root.path().join("b.json"), room("a.json", "entry"))?;
        let level = LinkedScenes::load(root.path(), Path::new("a.json"))?;
        assert_eq!(level.iter().count(), 2);
        std::fs::write(root.path().join("b.json"), room("a.json", "missing"))?;
        let error = LinkedScenes::load(root.path(), Path::new("a.json"))
            .err()
            .unwrap();
        assert!(
            steelgum_platform::error_chain::ErrorChain(&error)
                .to_string()
                .contains("missing")
        );
        Ok(())
    }
}

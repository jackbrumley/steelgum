//! What the editor shows for the scenes and objects `steelgum.json` names
//! by UUID: each scene's file and each bound object's label.
//!
//! The manifest stores UUIDs, so a panel that lists a gameplay binding or
//! the starting scene reads them here. They are read when the manifest is,
//! not on every frame.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use steelgum::Uuid;
use steelgum::identity::project_files::ProjectFiles;
use steelgum::project::ProjectManifest;
use steelgum::scene_links::{SceneDirectory, read_scene};
use steelgum_platform::error_chain::ErrorChain;

/// The files and labels of the records a manifest names.
#[derive(Default)]
pub(crate) struct ManifestTargets {
    directory: SceneDirectory,
    /// The starting scene's file, or `None` when no scene has its UUID.
    starting: Option<PathBuf>,
    /// The label of each object a gameplay binding names.
    objects: BTreeMap<Uuid, String>,
    /// The UUID of every identified file, such as the models rendering
    /// profiles bind.
    files: Arc<ProjectFiles>,
    /// Why a scene or object could not be found, for the editor's status.
    problem: Option<String>,
}

impl ManifestTargets {
    /// Read the project's scene directory and the scenes the bindings name.
    pub(crate) fn load(root: &Path, manifest: &ProjectManifest) -> Self {
        let directory = match SceneDirectory::load(root) {
            Ok(directory) => directory,
            Err(error) => {
                return Self {
                    problem: Some(format!(
                        "Could not list the project's scenes: {}",
                        ErrorChain(&error)
                    )),
                    ..Self::default()
                };
            }
        };
        let mut problem = None;
        // Shown in the status: with no file UUIDs, bound models draw as
        // boxes, each with a notice over the view.
        let files = match ProjectFiles::load(root) {
            Ok(files) => Arc::new(files),
            Err(error) => {
                problem = Some(format!(
                    "Could not read the project's file UUIDs: {}",
                    ErrorChain(&error)
                ));
                Arc::default()
            }
        };
        let starting = match directory.starting_scene(manifest.scene) {
            Ok(path) => Some(path.to_owned()),
            Err(error) => {
                problem = Some(ErrorChain(&error).to_string());
                None
            }
        };
        let mut objects = BTreeMap::new();
        for binding in &manifest.gameplay_bindings {
            let Some(path) = directory.path(binding.scene) else {
                continue;
            };
            match read_scene(root, path) {
                Ok(file) => {
                    if let Some(label) = file.scene.label_of(binding.object) {
                        objects.insert(binding.object, label.to_owned());
                    }
                }
                Err(error) => problem = Some(ErrorChain(&error).to_string()),
            }
        }
        Self {
            directory,
            starting,
            objects,
            files,
            problem,
        }
    }

    pub(crate) fn files(&self) -> Arc<ProjectFiles> {
        Arc::clone(&self.files)
    }

    pub(crate) fn starting_scene(&self) -> Option<&Path> {
        self.starting.as_deref()
    }

    /// The project's scenes, by UUID.
    pub(crate) fn directory(&self) -> &SceneDirectory {
        &self.directory
    }

    /// The file of the scene with this UUID.
    pub(crate) fn scene_path(&self, uuid: Uuid) -> Option<&Path> {
        self.directory.path(uuid)
    }

    /// The scene's path, or its UUID when no file has it.
    pub(crate) fn describe_scene(&self, uuid: Uuid) -> String {
        self.directory.describe(uuid)
    }

    /// A bound object's label, or its UUID when its scene does not define it.
    pub(crate) fn describe_object(&self, uuid: Uuid) -> String {
        self.objects
            .get(&uuid)
            .cloned()
            .unwrap_or_else(|| uuid.to_string())
    }

    pub(crate) fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

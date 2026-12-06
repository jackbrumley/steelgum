//! Asset files in a project's assets folder: importing a model, texture set
//! or sound with its provenance ([`import`]), and removing a file.
//!
//! The editor's Assets panel, its `assets.import` command,
//! `steelgum --import-asset` and `steelgum_import_asset` all call these
//! operations. Writes go through `file_edit`, which owns creating authored
//! files, and provenance through `identity::files`, which owns the `.uid`
//! sidecars.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::identity::files::FileIdentityError;
use crate::project::{ProjectError, ProjectManifest, resolve_project_path};

mod asset_type;
pub mod import;
mod provenance;

pub use asset_type::{AssetType, TextureRole};
pub use provenance::{ProvenanceChange, provenance, set_provenance};

/// The assets folder a project uses when its manifest names none.
pub const DEFAULT_FOLDER: &str = "assets";

#[derive(Debug, Error)]
pub enum AssetError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("{0}")]
    Invalid(String),
    #[error("{0} already exists in the assets folder")]
    Exists(PathBuf),
    #[error("could not {action}")]
    Io { action: String, source: io::Error },
    #[error("{path} does not load: {reason}")]
    Broken { path: PathBuf, reason: String },
    #[error("could not record the provenance of {file}")]
    Provenance {
        file: PathBuf,
        source: Box<FileIdentityError>,
    },
}

fn io_error(action: impl Into<String>) -> impl FnOnce(io::Error) -> AssetError {
    let action = action.into();
    move |source| AssetError::Io { action, source }
}

/// The canonical assets folder of the project at `root`, created if it does
/// not exist yet. Every folder on the way must stay inside the project.
pub fn directory(root: &Path) -> Result<PathBuf, AssetError> {
    let relative = ProjectManifest::discover(root)?
        .and_then(|project| project.assets)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_FOLDER));
    let project = root
        .canonicalize()
        .map_err(io_error("open the project folder"))?;
    let mut folder = project.clone();
    for component in relative.components() {
        folder.push(component);
        match fs::create_dir(&folder) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(io_error(format!("create {}", folder.display()))(error));
            }
        }
        folder = folder
            .canonicalize()
            .map_err(io_error(format!("open {}", folder.display())))?;
        if !folder.starts_with(&project) {
            return Err(AssetError::Invalid(
                "The assets folder resolves outside the project.".into(),
            ));
        }
    }
    Ok(resolve_project_path(root, &relative)?)
}

/// Remove the regular file `relative` from the assets folder `folder` of
/// the project at `root`.
pub fn remove(root: &Path, folder: &Path, relative: &Path) -> Result<(), AssetError> {
    let requested = resolve_project_path(folder, relative)?;
    let project = root
        .canonicalize()
        .map_err(io_error("open the project folder"))?;
    if !requested.starts_with(project) {
        return Err(AssetError::Invalid(
            "The asset resolves outside the project.".into(),
        ));
    }
    let path = folder.join(relative);
    let metadata =
        fs::symlink_metadata(&path).map_err(io_error(format!("read {}", relative.display())))?;
    if !metadata.is_file() {
        return Err(AssetError::Invalid(
            "The asset is no longer a regular file.".into(),
        ));
    }
    fs::remove_file(&path).map_err(io_error(format!("remove {}", relative.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_a_file_from_the_assets_folder_only() {
        let project = tempfile::tempdir().unwrap();
        let assets = directory(project.path()).unwrap();
        fs::write(assets.join("mesh.txt"), "original").unwrap();
        remove(project.path(), &assets, Path::new("mesh.txt")).unwrap();
        assert!(!assets.join("mesh.txt").exists());
        assert!(remove(project.path(), &assets, Path::new("../steelgum.json")).is_err());
        fs::create_dir(assets.join("folder")).unwrap();
        assert!(matches!(
            remove(project.path(), &assets, Path::new("folder")),
            Err(AssetError::Invalid(_))
        ));
    }
}

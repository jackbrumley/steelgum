//! Asset files in a project's assets folder: importing a file without
//! overwriting one, and removing one.
//!
//! The editor's Assets panel calls these operations. A command line or MCP
//! tool for importing must call them too. Writes go through `file_edit`,
//! which owns creating authored files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::project::{ProjectError, ProjectManifest, resolve_project_path};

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
    #[error("could not {action}: {source}")]
    Io { action: String, source: io::Error },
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

/// Copy the file at `source` into the project's assets folder under its own
/// name, never replacing an existing asset. Returns the name relative to the
/// assets folder.
pub fn import(root: &Path, source: &Path) -> Result<PathBuf, AssetError> {
    let name = source
        .file_name()
        .ok_or_else(|| AssetError::Invalid("The asset needs a file name.".into()))?;
    if name.to_string_lossy().starts_with('.') {
        return Err(AssetError::Invalid(
            "Choose a file with a visible name.".into(),
        ));
    }
    let reading = || io_error(format!("read {}", source.display()));
    if !source.metadata().map_err(reading())?.is_file() {
        return Err(AssetError::Invalid("Choose an asset file.".into()));
    }
    let folder = directory(root)?;
    let file = fs::File::open(source).map_err(reading())?;
    let created = crate::file_edit::create_new(&folder.join(name), file)
        .map_err(io_error(format!("import {}", source.display())))?;
    if !created {
        return Err(AssetError::Exists(PathBuf::from(name)));
    }
    Ok(PathBuf::from(name))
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
    fn imports_and_removes_a_file_without_overwriting_an_existing_asset() {
        let source = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let file = source.path().join("mesh.txt");
        fs::write(&file, "original").unwrap();
        let name = import(project.path(), &file).unwrap();
        let assets = project.path().join(DEFAULT_FOLDER);
        fs::write(&file, "replacement").unwrap();
        assert!(matches!(
            import(project.path(), &file),
            Err(AssetError::Exists(_))
        ));
        assert_eq!(fs::read_to_string(assets.join(&name)).unwrap(), "original");
        remove(project.path(), &assets, &name).unwrap();
        assert!(!assets.join(&name).exists());
        assert!(file.exists());
    }

    #[test]
    fn refuses_hidden_files_and_folders() {
        let source = tempfile::tempdir().unwrap();
        let project = tempfile::tempdir().unwrap();
        let hidden = source.path().join(".secret");
        fs::write(&hidden, "x").unwrap();
        assert!(matches!(
            import(project.path(), &hidden),
            Err(AssetError::Invalid(_))
        ));
        assert!(matches!(
            import(project.path(), source.path()),
            Err(AssetError::Invalid(_))
        ));
    }
}

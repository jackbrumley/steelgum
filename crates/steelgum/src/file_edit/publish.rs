//! Publishing files a tool made outside the project, such as a recipe
//! run's models and textures, into the project all at once.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::{create_new, replace_unchanged};
use crate::project::{ProjectError, resolve_project_path, validate_relative};

/// One project file to create or replace from a staged file.
pub struct Publication<'a> {
    /// The project-relative path to write.
    pub path: &'a Path,
    /// The finished file, outside the project or beside it.
    pub source: &'a Path,
    /// `None` when the file must not exist yet. Otherwise the bytes the
    /// caller read and agreed to replace; a file that changed since is stale.
    pub replaces: Option<&'a [u8]>,
}

#[derive(Debug, Error)]
pub enum PublishError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("{0} already exists")]
    Exists(PathBuf),
    #[error("{0} changed since it was read")]
    Stale(PathBuf),
    #[error("could not read the staged file for {path}")]
    Source { path: PathBuf, source: io::Error },
    #[error("could not write {path}")]
    Write { path: PathBuf, source: io::Error },
    #[error("{failure}. These files were written and could not be put back: {}", super::list(.unrestored))]
    Unrestored {
        failure: Box<PublishError>,
        unrestored: Vec<PathBuf>,
    },
}

/// A publication with its target resolved and its new bytes for a replacement.
struct Written<'a> {
    publication: &'a Publication<'a>,
    target: PathBuf,
    changed: Option<Vec<u8>>,
}

/// Write every file into the project at `root`, or none. Missing folders
/// inside the project are created. Each file is published atomically; if
/// a later one fails, the files already written are removed or put back,
/// and the error names any that could not be.
pub fn publish_files(root: &Path, files: &[Publication<'_>]) -> Result<(), PublishError> {
    let mut written: Vec<Written<'_>> = Vec::with_capacity(files.len());
    for publication in files {
        match publish(root, publication) {
            Ok(done) => written.push(done),
            Err(failure) => {
                let unrestored: Vec<PathBuf> = written
                    .iter()
                    .filter(|done| !undo(done))
                    .map(|done| done.publication.path.to_owned())
                    .collect();
                if unrestored.is_empty() {
                    return Err(failure);
                }
                return Err(PublishError::Unrestored {
                    failure: Box::new(failure),
                    unrestored,
                });
            }
        }
    }
    Ok(())
}

fn publish<'a>(root: &Path, publication: &'a Publication<'a>) -> Result<Written<'a>, PublishError> {
    let path = publication.path;
    validate_relative(path)?;
    let name = path.file_name().ok_or_else(|| ProjectError::Invalid {
        path: path.to_owned(),
        reason: "expected a file name",
    })?;
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            fs::create_dir_all(root.join(parent)).map_err(|source| PublishError::Write {
                path: path.to_owned(),
                source,
            })?;
            resolve_project_path(root, parent)?
        }
        _ => root.canonicalize().map_err(|source| ProjectError::Read {
            path: root.to_owned(),
            source,
        })?,
    };
    let target = folder.join(name);
    let write = |source| PublishError::Write {
        path: path.to_owned(),
        source,
    };
    let read = |source| PublishError::Source {
        path: path.to_owned(),
        source,
    };
    match publication.replaces {
        None => {
            let staged = File::open(publication.source).map_err(read)?;
            if !create_new(&target, staged).map_err(write)? {
                return Err(PublishError::Exists(path.to_owned()));
            }
            Ok(Written {
                publication,
                target,
                changed: None,
            })
        }
        Some(expected) => {
            let changed = fs::read(publication.source).map_err(read)?;
            if !replace_unchanged(&root.join(path), &target, expected, &changed).map_err(write)? {
                return Err(PublishError::Stale(path.to_owned()));
            }
            Ok(Written {
                publication,
                target,
                changed: Some(changed),
            })
        }
    }
}

/// Remove a created file or put a replaced one back. Whether it worked.
fn undo(done: &Written<'_>) -> bool {
    match (&done.changed, done.publication.replaces) {
        (Some(changed), Some(expected)) => {
            matches!(
                replace_unchanged(&done.target, &done.target, changed, expected),
                Ok(true)
            )
        }
        _ => fs::remove_file(&done.target).is_ok(),
    }
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;

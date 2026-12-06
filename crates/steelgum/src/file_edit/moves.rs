//! Moving authored files as part of an all-or-nothing batch, such as the
//! project upgrade moving scenes into `scenes/`.

use std::fs;
use std::path::{Path, PathBuf};

use super::{ReplaceError, Replacement, create_new, replace_many};
use crate::project::resolve_project_path;

/// One project file that moves to a new path with new text.
pub(crate) struct Move<'a> {
    /// The project-relative path the file has now.
    pub from: &'a Path,
    /// The project-relative path it moves to, where no file may exist.
    pub to: &'a Path,
    /// The text the caller read at `from`.
    pub expected: &'a [u8],
    /// The text written at `to`.
    pub changed: &'a [u8],
}

/// Replace every file in `replacements` and move every file in `moves`, or
/// change nothing.
///
/// Each destination is created first, never over an existing file, then the
/// replacements are written, and only then is each moved file's old path
/// removed. If a step fails, the destinations already created are removed
/// again. A failure to remove an old path is reported with the files that
/// now exist twice.
pub(crate) fn replace_and_move(
    root: &Path,
    replacements: &[Replacement<'_>],
    moves: &[Move<'_>],
) -> Result<(), ReplaceError> {
    for moved in moves {
        let source = resolve_project_path(root, moved.from)?;
        let current = fs::read(&source).map_err(|source| ReplaceError::Read {
            path: moved.from.to_owned(),
            source,
        })?;
        if current != moved.expected {
            return Err(ReplaceError::Stale(moved.from.to_owned()));
        }
    }
    let mut created: Vec<PathBuf> = Vec::new();
    let undo = |created: &[PathBuf], failure: ReplaceError| {
        let unrestored: Vec<PathBuf> = created
            .iter()
            .filter(|path| fs::remove_file(root.join(path)).is_err())
            .cloned()
            .collect();
        if unrestored.is_empty() {
            failure
        } else {
            ReplaceError::Unrestored {
                failure: Box::new(failure),
                unrestored,
            }
        }
    };
    for moved in moves {
        let target = root.join(moved.to);
        let written = match target.parent() {
            Some(folder) => fs::create_dir_all(folder)
                .and_then(|()| folder.canonicalize())
                .and_then(|folder| {
                    let name = target.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
                    create_new(&folder.join(name), moved.changed)
                }),
            None => Err(std::io::ErrorKind::InvalidInput.into()),
        };
        let failure = match written {
            Ok(true) => {
                created.push(moved.to.to_owned());
                continue;
            }
            Ok(false) => ReplaceError::Exists(moved.to.to_owned()),
            Err(source) => ReplaceError::Write {
                path: moved.to.to_owned(),
                source,
            },
        };
        return Err(undo(&created, failure));
    }
    if let Err(failure) = replace_many(root, replacements) {
        return Err(undo(&created, failure));
    }
    let twice: Vec<PathBuf> = moves
        .iter()
        .filter(|moved| fs::remove_file(root.join(moved.from)).is_err())
        .map(|moved| moved.from.to_owned())
        .collect();
    if twice.is_empty() {
        Ok(())
    } else {
        Err(ReplaceError::NotRemoved(twice))
    }
}

#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;

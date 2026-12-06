//! The single owner of staged file writes: a file is written to a temporary
//! file in its folder, then published into place in one step.
//!
//! Authored project files get JSON text edits, stale-checked atomic
//! replacement, all-or-nothing replacement of several files, and creating a
//! file without overwriting one. Per-user local state (settings, recent
//! projects, logs, history) is not authored and nobody reviews it, so
//! [`replace_local_state`] and [`create_local_state`] publish it without a
//! stale check.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use thiserror::Error;

use crate::project::{ProjectError, resolve_project_path};

pub(crate) mod moves;
mod publish;
pub use publish::{Publication, PublishError, publish_files};

pub(crate) fn remove_json(source: &str, start: usize, end: usize) -> String {
    let following = source[end..].trim_start();
    let preceding = source[..start].trim_end();
    let mut changed = source.to_owned();
    let range = if following.starts_with(',') {
        // An entry on its own line takes its line break and indent with it.
        let line_start = source[..start]
            .rfind('\n')
            .filter(|&at| source[at..start].trim().is_empty());
        line_start.unwrap_or(start)..source.len() - following.len() + 1
    } else if preceding.ends_with(',') {
        preceding.len() - 1..end
    } else {
        start..end
    };
    changed.replace_range(range, "");
    changed
}

/// Insert a JSON entry before a collection's closing delimiter.
pub(crate) fn append_json(
    source: &mut String,
    range: std::ops::Range<usize>,
    entry: &str,
    comma: bool,
) {
    let inner = &source[range.start..range.end - 1];
    let insert_at = range.start + inner.trim_end().len();
    let trailing = &source[insert_at..range.end - 1];
    let prefix = if comma { "," } else { "" };
    let addition = match trailing.rsplit_once('\n') {
        Some((_, indent)) => format!("{prefix}\n{indent}  {entry}"),
        None => format!("{prefix} {entry}"),
    };
    source.insert_str(insert_at, &addition);
}

/// Publish a validated edit after checking the reviewed file and its path again.
///
/// `requested` is the path the caller named and `target` its canonical form.
/// Returns `Ok(false)`, writing nothing, when the path now resolves elsewhere
/// or the file no longer holds `expected`.
pub(crate) fn replace_unchanged(
    requested: &Path,
    target: &Path,
    expected: &[u8],
    changed: &[u8],
) -> io::Result<bool> {
    let parent = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut temporary = NamedTempFile::new_in(parent)?;
    temporary.write_all(changed)?;
    temporary
        .as_file()
        .set_permissions(fs::metadata(target)?.permissions())?;
    temporary.as_file().sync_all()?;
    if requested.canonicalize()? != target || fs::read(target)? != expected {
        return Ok(false);
    }
    temporary.persist(target).map_err(|error| error.error)?;
    Ok(true)
}

/// Create `target` with everything `contents` reads, never replacing an
/// existing file. A reader lets a large file stream in without being held
/// in memory; pass `text.as_bytes()` for text.
///
/// The folder must exist and be canonical, so a folder swapped for a link
/// while the file was staged cannot redirect the write. Returns `Ok(false)`,
/// writing nothing, when a file already exists at `target`.
pub(crate) fn create_new(target: &Path, contents: impl io::Read) -> io::Result<bool> {
    let folder = target.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let staged = stage(folder, contents)?;
    if folder.canonicalize()? != folder {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a plain folder", folder.display()),
        ));
    }
    publish_new(staged, target)
}

/// Replace a per-user state file with `contents` in one step, creating its
/// folder. A reader never sees a half-written file. There is no stale check:
/// local state is not authored, and the last writer wins.
pub fn replace_local_state(path: &Path, contents: &[u8]) -> io::Result<()> {
    let staged = stage(local_state_folder(path)?, contents)?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Create a per-user state file with everything `contents` reads, creating
/// its folder and never replacing an existing file. Returns `Ok(false)`,
/// writing nothing, when a file already exists at `path`.
pub fn create_local_state(path: &Path, contents: impl io::Read) -> io::Result<bool> {
    let staged = stage(local_state_folder(path)?, contents)?;
    publish_new(staged, path)
}

/// The created folder a local state file is staged in; `.` for a bare name.
fn local_state_folder(path: &Path) -> io::Result<&Path> {
    let folder = match path.parent() {
        Some(folder) if folder.as_os_str().is_empty() => Path::new("."),
        Some(folder) => folder,
        None => return Err(io::ErrorKind::InvalidInput.into()),
    };
    fs::create_dir_all(folder)?;
    Ok(folder)
}

/// Write `contents` to a temporary file in `folder` and flush it to disk, so
/// publishing it cannot leave a partial file.
fn stage(folder: &Path, mut contents: impl io::Read) -> io::Result<NamedTempFile> {
    let mut staged = NamedTempFile::new_in(folder)?;
    io::copy(&mut contents, &mut staged)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

fn publish_new(staged: NamedTempFile, target: &Path) -> io::Result<bool> {
    match staged.persist_noclobber(target) {
        Ok(_) => Ok(true),
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error.error),
    }
}

/// One project file in an all-or-nothing replacement.
pub(crate) struct Replacement<'a> {
    /// The project-relative path, as errors report it.
    pub path: &'a Path,
    /// The text the caller read and planned the change from.
    pub expected: &'a [u8],
    pub changed: &'a [u8],
}

#[derive(Debug, Error)]
pub enum ReplaceError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("{0} changed since it was read")]
    Stale(PathBuf),
    #[error("could not read {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not write {path}")]
    Write { path: PathBuf, source: io::Error },
    #[error("{0} already exists, so no file can move there")]
    Exists(PathBuf),
    #[error("the moved files were written at their new paths, but these old copies could not be removed; delete them: {}", list(.0))]
    NotRemoved(Vec<PathBuf>),
    #[error("{failure}. These files were changed and could not be put back: {}", list(.unrestored))]
    Unrestored {
        failure: Box<ReplaceError>,
        unrestored: Vec<PathBuf>,
    },
}

fn list(paths: &[PathBuf]) -> String {
    let names: Vec<String> = paths
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    names.join(", ")
}

/// A replacement with its path inside the project resolved.
struct Resolved<'a> {
    replacement: &'a Replacement<'a>,
    requested: PathBuf,
    target: PathBuf,
}

/// Replace every file in the project at `root`, or none.
///
/// Every file must still hold its `expected` text before the first write.
/// Each file is replaced atomically and checked again as it is written. If a
/// later file fails, the files already written are put back, and the error
/// names any that could not be.
pub(crate) fn replace_many(root: &Path, files: &[Replacement<'_>]) -> Result<(), ReplaceError> {
    replace_each(root, files, |file, from, to| {
        replace_unchanged(&file.requested, &file.target, from, to)
    })
}

/// [`replace_many`] with the per-file publish step passed in, so tests can
/// fail a chosen write.
fn replace_each(
    root: &Path,
    files: &[Replacement<'_>],
    mut publish: impl FnMut(&Resolved<'_>, &[u8], &[u8]) -> io::Result<bool>,
) -> Result<(), ReplaceError> {
    let resolved = resolve_unchanged(root, files)?;
    for (index, file) in resolved.iter().enumerate() {
        let replacement = file.replacement;
        let failure = match publish(file, replacement.expected, replacement.changed) {
            Ok(true) => continue,
            Ok(false) => ReplaceError::Stale(replacement.path.to_owned()),
            Err(source) => ReplaceError::Write {
                path: replacement.path.to_owned(),
                source,
            },
        };
        let unrestored: Vec<PathBuf> = resolved[..index]
            .iter()
            .filter(|done| {
                let written = done.replacement;
                !matches!(publish(done, written.changed, written.expected), Ok(true))
            })
            .map(|done| done.replacement.path.to_owned())
            .collect();
        if unrestored.is_empty() {
            return Err(failure);
        }
        return Err(ReplaceError::Unrestored {
            failure: Box::new(failure),
            unrestored,
        });
    }
    Ok(())
}

/// Resolve every path and check every file before anything is written.
fn resolve_unchanged<'a>(
    root: &Path,
    files: &'a [Replacement<'a>],
) -> Result<Vec<Resolved<'a>>, ReplaceError> {
    let mut resolved = Vec::with_capacity(files.len());
    for replacement in files {
        let target = resolve_project_path(root, replacement.path)?;
        let current = fs::read(&target).map_err(|source| ReplaceError::Read {
            path: replacement.path.to_owned(),
            source,
        })?;
        if current != replacement.expected {
            return Err(ReplaceError::Stale(replacement.path.to_owned()));
        }
        resolved.push(Resolved {
            replacement,
            requested: root.join(replacement.path),
            target,
        });
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests;

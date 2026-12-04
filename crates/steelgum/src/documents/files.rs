//! Reading and writing document files inside the project.

use std::path::{Path, PathBuf};

use super::{DocumentError, MAX_DOCUMENT_BYTES};

/// A document's text, or `None` when the file does not exist.
pub(super) fn read_text(root: &Path, path: &Path) -> Result<Option<String>, DocumentError> {
    let full = root.join(path);
    match std::fs::metadata(&full) {
        Ok(metadata) if metadata.len() > MAX_DOCUMENT_BYTES => {
            return Err(DocumentError::Invalid(format!(
                "{} is larger than 8 MiB",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(DocumentError::Io {
                path: path.to_owned(),
                source,
            });
        }
    }
    let resolved = crate::project::resolve_project_path(root, path)?;
    std::fs::read_to_string(resolved)
        .map(Some)
        .map_err(|source| DocumentError::Io {
            path: path.to_owned(),
            source,
        })
}

/// The `.json` files directly inside a project folder, sorted.
pub(super) fn json_files(root: &Path, folder: &Path) -> Result<Vec<PathBuf>, DocumentError> {
    let entries = match std::fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(DocumentError::Io {
                path: folder.to_owned(),
                source,
            });
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| DocumentError::Io {
            path: folder.to_owned(),
            source,
        })?;
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && entry.path().extension().is_some_and(|ext| ext == "json") {
            files.push(folder.join(entry.file_name()));
        }
    }
    files.sort();
    Ok(files)
}

/// Replace the file if it still holds `expected`, or create it when
/// `expected` is `None` and no file exists.
pub(super) fn write(
    root: &Path,
    path: &Path,
    expected: Option<&str>,
    text: &str,
) -> Result<(), DocumentError> {
    let io = |source| DocumentError::Io {
        path: path.to_owned(),
        source,
    };
    match expected {
        Some(expected) => {
            let target = crate::project::resolve_project_path(root, path)?;
            let replaced = crate::file_edit::replace_unchanged(
                &root.join(path),
                &target,
                expected.as_bytes(),
                text.as_bytes(),
            )
            .map_err(io)?;
            if !replaced {
                return Err(DocumentError::Stale {
                    path: path.to_owned(),
                });
            }
            Ok(())
        }
        None => {
            let full = root.join(path);
            let folder = full
                .parent()
                .ok_or_else(|| DocumentError::Invalid("a document needs a folder".into()))?;
            std::fs::create_dir_all(folder).map_err(io)?;
            let resolved_root = root.canonicalize().map_err(io)?;
            if !folder
                .canonicalize()
                .map_err(io)?
                .starts_with(&resolved_root)
            {
                return Err(DocumentError::Invalid(format!(
                    "{} resolves outside the project",
                    path.display()
                )));
            }
            let mut file = tempfile::NamedTempFile::new_in(folder).map_err(io)?;
            std::io::Write::write_all(&mut file, text.as_bytes()).map_err(io)?;
            file.persist_noclobber(&full)
                .map_err(|error| match error.error.kind() {
                    std::io::ErrorKind::AlreadyExists => DocumentError::Exists {
                        path: path.to_owned(),
                    },
                    _ => io(error.error),
                })?;
            Ok(())
        }
    }
}

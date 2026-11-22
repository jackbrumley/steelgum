//! Validated, stale-checked writes of the material library.

use std::io::{self, Write as _};
use std::path::Path;

use tempfile::NamedTempFile;

use super::{LIBRARY_VERSION, MATERIALS_FILE, MaterialError, MaterialLibrary, SurfaceMaterial};

/// The library text on either side of an edit.
#[derive(Debug)]
pub struct MaterialEditReceipt {
    pub before: Option<String>,
    pub after: String,
    /// True when the edit added a material rather than replacing one.
    pub created: bool,
}

/// Add a material, or replace the one with the same ID, in the library text the caller read.
///
/// `expected` is the library text the caller saw, or `None` when the project
/// had no library. The whole library, including every texture file, is
/// validated before anything is written.
pub fn save_material(
    root: &Path,
    expected: Option<&str>,
    material: SurfaceMaterial,
) -> Result<MaterialEditReceipt, MaterialError> {
    let path = root.join(MATERIALS_FILE);
    let current = read_current(&path)?;
    if current.as_deref() != expected {
        return Err(MaterialError::Stale);
    }
    let mut library = match &current {
        Some(text) => MaterialLibrary::parse(text)?,
        None => MaterialLibrary {
            version: LIBRARY_VERSION,
            materials: Vec::new(),
        },
    };
    let created = match library
        .materials
        .iter_mut()
        .find(|existing| existing.id == material.id)
    {
        Some(existing) => {
            *existing = material;
            false
        }
        None => {
            library.materials.push(material);
            true
        }
    };
    library.validate()?;
    library.check_files(root)?;
    let mut after =
        serde_json::to_string_pretty(&library).map_err(|source| MaterialError::Parse {
            path: path.clone(),
            source,
        })?;
    after.push('\n');
    if current.as_deref() != Some(after.as_str()) {
        write_unchanged(&path, current.as_deref(), &after)?;
    }
    Ok(MaterialEditReceipt {
        before: current,
        after,
        created,
    })
}

fn read_current(path: &Path) -> Result<Option<String>, MaterialError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(MaterialError::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Replace the file atomically, only if it still holds `expected`.
fn write_unchanged(path: &Path, expected: Option<&str>, text: &str) -> Result<(), MaterialError> {
    let failed = |source| MaterialError::Write {
        path: path.to_owned(),
        source,
    };
    let parent = path
        .parent()
        .ok_or_else(|| failed(io::ErrorKind::InvalidInput.into()))?;
    let mut temporary = NamedTempFile::new_in(parent).map_err(failed)?;
    temporary.write_all(text.as_bytes()).map_err(failed)?;
    temporary.as_file().sync_all().map_err(failed)?;
    match expected {
        Some(expected) => {
            if read_current(path)?.as_deref() != Some(expected) {
                return Err(MaterialError::Stale);
            }
            temporary
                .persist(path)
                .map_err(|error| failed(error.error))?;
        }
        None => {
            temporary.persist_noclobber(path).map_err(|error| {
                if error.error.kind() == io::ErrorKind::AlreadyExists {
                    MaterialError::Stale
                } else {
                    failed(error.error)
                }
            })?;
        }
    }
    Ok(())
}

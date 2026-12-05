//! Validated, stale-checked writes of the material library.

use std::io;
use std::path::Path;

use crate::file_edit;
use crate::project::{ProjectError, resolve_project_path};

use super::{LIBRARY_VERSION, MATERIALS_FILE, MaterialError, MaterialLibrary, SurfaceMaterial};
use steelgum_platform::error_chain::ErrorChain;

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
        write_library(root, current.as_deref(), &after)?;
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

/// Replace the library if it still holds `expected`, or create it when the
/// caller saw none and none exists yet.
fn write_library(root: &Path, expected: Option<&str>, text: &str) -> Result<(), MaterialError> {
    let path = root.join(MATERIALS_FILE);
    let failed = |source| MaterialError::Write {
        path: path.clone(),
        source,
    };
    let written = match expected {
        Some(expected) => {
            let target = resolve_project_path(root, Path::new(MATERIALS_FILE)).map_err(
                |error| match error {
                    ProjectError::Read { source, .. }
                        if source.kind() == io::ErrorKind::NotFound =>
                    {
                        MaterialError::Stale
                    }
                    other => failed(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        ErrorChain(&other).to_string(),
                    )),
                },
            )?;
            file_edit::replace_unchanged(&path, &target, expected.as_bytes(), text.as_bytes())
        }
        None => {
            let folder = root.canonicalize().map_err(failed)?;
            file_edit::create_new(&folder.join(MATERIALS_FILE), text.as_bytes())
        }
    };
    if written.map_err(failed)? {
        Ok(())
    } else {
        Err(MaterialError::Stale)
    }
}

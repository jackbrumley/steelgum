//! Sidecars the format migration needs: a migrated reference to a file
//! stores the UUID [`super::derive`] gives its path, so the project upgrade
//! writes each such file's sidecar with that same UUID.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{
    FileIdentity, FileIdentityError, FileIndex, Uuid, adoptable, derive, is_sidecar, own_format,
    project_files, sidecar_path, write_sidecar,
};

/// A sidecar the upgrade writes, so a migrated reference finds its file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DerivedSidecar {
    pub file: PathBuf,
    pub uuid: Uuid,
}

/// The sidecars that the file references `referenced` need: each UUID that
/// no sidecar holds yet but that [`derive`] gives a project file's path.
/// A UUID that matches neither stays for validation to report. `index` is
/// the project's sidecars, loaded by the caller before it plans anything.
pub fn needed_sidecars(
    root: &Path,
    index: &FileIndex,
    project: Uuid,
    referenced: &[Uuid],
) -> Result<Vec<DerivedSidecar>, FileIdentityError> {
    let missing: Vec<Uuid> = referenced
        .iter()
        .copied()
        .filter(|uuid| index.path(*uuid).is_err())
        .collect();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let mut derived = BTreeMap::new();
    for file in project_files(root, Path::new(""))? {
        if is_sidecar(&file) || own_format(&file) || index.uuid(&file).is_some() {
            continue;
        }
        derived.insert(derive(project, &file), file);
    }
    let mut needed: Vec<DerivedSidecar> = Vec::new();
    for uuid in missing {
        if let Some(file) = derived.get(&uuid)
            && !needed.iter().any(|sidecar| sidecar.uuid == uuid)
        {
            needed.push(DerivedSidecar {
                file: file.clone(),
                uuid,
            });
        }
    }
    needed.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(needed)
}

/// Write the sidecar of a derived file identity. Refuses a file that may
/// not have one and a sidecar that already exists.
pub fn create_derived(root: &Path, sidecar: &DerivedSidecar) -> Result<(), FileIdentityError> {
    let resolved = adoptable(root, &sidecar.file)?;
    if write_sidecar(&resolved, &FileIdentity::new(sidecar.uuid, None))? {
        Ok(())
    } else {
        Err(FileIdentityError::Raced(sidecar_path(&sidecar.file)))
    }
}

/// Remove a sidecar [`create_derived`] wrote, when the rest of the upgrade
/// failed and its files were put back.
pub fn remove_derived(root: &Path, sidecar: &DerivedSidecar) -> Result<(), FileIdentityError> {
    let path = sidecar_path(&sidecar.file);
    std::fs::remove_file(root.join(&path))
        .map_err(|source| FileIdentityError::Write { path, source })
}

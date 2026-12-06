//! The project's sidecar index: every `.uid` sidecar read and checked, and
//! which file each UUID names. [`FileIndex::load`] is the one reader of a
//! whole project's sidecars, and it reports every broken one at once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::{FileIdentity, FileIdentityError, Uuid, load_sidecar, project_files, sidecar_target};

/// Every sidecar in a project: which file each UUID names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileIndex {
    files: BTreeMap<Uuid, PathBuf>,
}

impl FileIndex {
    /// Read every sidecar in the project at `root`. An invalid or orphaned
    /// sidecar, or two with one UUID, is an error that names every broken
    /// sidecar, not only the first.
    pub fn load(root: &Path) -> Result<Self, FileIdentityError> {
        let mut files = BTreeMap::new();
        let mut broken = Vec::new();
        for sidecar in project_files(root, Path::new(""))? {
            let Some(file) = sidecar_target(&sidecar) else {
                continue;
            };
            let uuid = match read_sidecar(root, &sidecar) {
                Ok(identity) => identity.uuid,
                Err(error) => {
                    broken.push(error);
                    continue;
                }
            };
            if let Some(first) = files.insert(uuid, file.clone()) {
                broken.push(FileIdentityError::Duplicate {
                    uuid,
                    first,
                    second: file,
                });
            }
        }
        match broken.len() {
            0 => Ok(Self { files }),
            1 => Err(broken.remove(0)),
            _ => Err(FileIdentityError::Broken(broken)),
        }
    }

    /// The project-relative file with this UUID.
    pub fn path(&self, uuid: Uuid) -> Result<&Path, FileIdentityError> {
        self.files
            .get(&uuid)
            .map(PathBuf::as_path)
            .ok_or(FileIdentityError::Unknown(uuid))
    }

    /// The UUID of a project-relative file, when it has a sidecar.
    pub fn uuid(&self, file: &Path) -> Option<Uuid> {
        self.files
            .iter()
            .find(|(_, path)| path.as_path() == file)
            .map(|(uuid, _)| *uuid)
    }

    /// Every identified file by UUID.
    pub fn iter(&self) -> impl Iterator<Item = (Uuid, &Path)> {
        self.files
            .iter()
            .map(|(uuid, path)| (*uuid, path.as_path()))
    }
}

/// Read and check the sidecar at the project-relative `sidecar`.
fn read_sidecar(root: &Path, sidecar: &Path) -> Result<FileIdentity, FileIdentityError> {
    let text =
        std::fs::read_to_string(root.join(sidecar)).map_err(|source| FileIdentityError::Read {
            path: sidecar.to_owned(),
            source,
        })?;
    load_sidecar(root, sidecar, &text)
}

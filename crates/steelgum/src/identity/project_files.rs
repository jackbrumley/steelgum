//! Every project file by its UUID, from its `.uid` sidecar ([`FileIndex`]).
//!
//! Documents store file references as UUIDs, and kinds report them as
//! stored ([`crate::kinds::FileRef::Uuid`]). This is the one resolver
//! that turns such a UUID into the file's project-relative path, for the
//! callers that need paths: the playable-closure copy, the reference
//! scan and the renderers' texture loading.

use std::path::{Path, PathBuf};

use thiserror::Error;

use super::Uuid;
use super::files::{FileIdentityError, FileIndex};

#[derive(Debug, Error)]
pub enum ProjectFileError {
    #[error("could not read the project's .uid sidecars")]
    Sidecars {
        #[source]
        source: FileIdentityError,
    },
    #[error(
        "no project file has the UUID {0}: give the file a .uid sidecar with steelgum --adopt-files, or name another file"
    )]
    Unknown(Uuid),
}

/// The UUID of every identified project file.
#[derive(Clone, Debug, Default)]
pub struct ProjectFiles {
    sidecars: FileIndex,
}

impl ProjectFiles {
    pub fn load(root: &Path) -> Result<Self, ProjectFileError> {
        Ok(Self {
            sidecars: FileIndex::load(root)
                .map_err(|source| ProjectFileError::Sidecars { source })?,
        })
    }

    /// The project-relative path of the file with this UUID.
    pub fn path(&self, uuid: Uuid) -> Result<&Path, ProjectFileError> {
        self.sidecars
            .path(uuid)
            .map_err(|_| ProjectFileError::Unknown(uuid))
    }

    /// [`Self::path`] as an owned path.
    pub fn path_buf(&self, uuid: Uuid) -> Result<PathBuf, ProjectFileError> {
        self.path(uuid).map(Path::to_path_buf)
    }

    /// The UUID of the file at the project-relative `path`, from its sidecar.
    pub fn uuid(&self, path: &Path) -> Option<Uuid> {
        self.sidecars.uuid(path)
    }
}

#[cfg(test)]
#[path = "project_files_tests.rs"]
mod tests;

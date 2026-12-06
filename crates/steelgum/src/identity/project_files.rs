//! Every project file by its UUID, whichever way the file keeps it: in a
//! `.uid` sidecar ([`FileIndex`]) or inside its own document
//! ([`KindFiles`]), as a preview model does.
//!
//! Documents store file references as UUIDs, and kinds report them as
//! stored ([`crate::kinds::NamedFile::File`]). This is the one resolver
//! that turns such a UUID into the file's project-relative path, for the
//! callers that need paths: the playable-closure copy, the reference
//! scan and the renderers' model loading.

use std::path::{Path, PathBuf};

use thiserror::Error;

use super::Uuid;
use super::files::{FileIdentityError, FileIndex};
use super::kind_files::{KindFileError, KindFiles};

#[derive(Debug, Error)]
pub enum ProjectFileError {
    #[error("could not read the project's .uid sidecars")]
    Sidecars {
        #[source]
        source: FileIdentityError,
    },
    #[error("could not read the UUIDs of the project's self-identifying files")]
    Own {
        #[source]
        source: KindFileError,
    },
    #[error(
        "no project file has the UUID {0}: give the file a .uid sidecar with steelgum --adopt-files, or name another file"
    )]
    Unknown(Uuid),
}

/// The UUID of every identified project file, both kinds together.
#[derive(Clone, Debug, Default)]
pub struct ProjectFiles {
    sidecars: FileIndex,
    own: KindFiles,
}

impl ProjectFiles {
    pub fn load(root: &Path) -> Result<Self, ProjectFileError> {
        Ok(Self {
            sidecars: FileIndex::load(root)
                .map_err(|source| ProjectFileError::Sidecars { source })?,
            own: KindFiles::load(root).map_err(|source| ProjectFileError::Own { source })?,
        })
    }

    /// The project-relative path of the file with this UUID.
    pub fn path(&self, uuid: Uuid) -> Result<&Path, ProjectFileError> {
        if let Some(path) = self.own.path(uuid) {
            return Ok(path);
        }
        self.sidecars
            .path(uuid)
            .map_err(|_| ProjectFileError::Unknown(uuid))
    }

    /// [`Self::path`] as an owned path.
    pub fn path_buf(&self, uuid: Uuid) -> Result<PathBuf, ProjectFileError> {
        self.path(uuid).map(Path::to_path_buf)
    }

    /// The UUID of the file at the project-relative `path`, from inside
    /// the file or from its sidecar.
    pub fn uuid(&self, path: &Path) -> Option<Uuid> {
        self.own.uuid(path).or_else(|| self.sidecars.uuid(path))
    }

    /// Whether the file at `path` stores its own UUID, as a preview model
    /// does, rather than keeping it in a sidecar.
    pub fn stores_own_uuid(&self, path: &Path) -> bool {
        self.own.uuid(path).is_some()
    }

    /// Every self-identifying file of kind `kind`, with its UUID, in UUID
    /// order.
    pub fn of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = (Uuid, &'a Path)> + 'a {
        self.own.of_kind(kind)
    }
}

#[cfg(test)]
#[path = "project_files_tests.rs"]
mod tests;

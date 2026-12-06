//! The UUIDs of files that store their own: every file of a registered
//! kind found by its name patterns, such as a preview model, whose
//! document holds the file's `uuid` at the top.
//!
//! A reference to such a file stores that UUID, so the file keeps its
//! identity when it moves and needs no `.uid` sidecar. [`KindFiles`] turns
//! a stored UUID back into the file's path. Scenes, which also store their
//! own UUID, have their own directory in [`crate::scene_directory`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use thiserror::Error;

use super::Uuid;
use super::files::{FileIdentityError, project_files};
use crate::kinds::{EngineKindsError, KindRegistry};
use steelgum_platform::error_chain::ErrorChain;

#[derive(Debug, Error)]
pub enum KindFileError {
    #[error(transparent)]
    Kinds(#[from] EngineKindsError),
    #[error("could not list the project's files")]
    Files {
        #[source]
        source: FileIdentityError,
    },
    #[error(
        "{first} and {second} both have the file UUID {uuid}; a copied file needs its own UUID"
    )]
    Duplicate {
        uuid: Uuid,
        first: PathBuf,
        second: PathBuf,
    },
    #[error("no {kind} file in the project has the UUID {uuid}")]
    Unknown { uuid: Uuid, kind: String },
    #[error("{uuid} is the {found} file {path}, not a {expected} file")]
    WrongKind {
        uuid: Uuid,
        path: PathBuf,
        found: String,
        expected: String,
    },
}

/// One file that stores its own UUID, with its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
struct OwnFile {
    path: PathBuf,
    kind: String,
}

/// Every file of a patterned kind that stores its own UUID, by UUID.
#[derive(Clone, Debug, Default)]
pub struct KindFiles {
    files: BTreeMap<Uuid, OwnFile>,
}

impl KindFiles {
    /// Read the UUID of every file a patterned, self-identifying kind's
    /// patterns match. A file whose UUID cannot be read, such as one of an
    /// older version, is left out; loading it reports why.
    pub fn load(root: &Path) -> Result<Self, KindFileError> {
        let registry = crate::kinds::engine()?;
        let paths =
            project_files(root, Path::new("")).map_err(|source| KindFileError::Files { source })?;
        let mut found = Self::default();
        for path in paths {
            let Some(kind) = own_uuid_kind(registry, &path) else {
                continue;
            };
            let text = match std::fs::read_to_string(root.join(&path)) {
                Ok(text) => text,
                Err(error) => {
                    steelgum_platform::log::warn(format_args!(
                        "Could not read {} for its file UUID: {}",
                        path.display(),
                        ErrorChain(&error)
                    ));
                    continue;
                }
            };
            if let Some(uuid) = stored_uuid(&text, kind) {
                found.insert(uuid, path, kind)?;
            }
        }
        Ok(found)
    }

    fn insert(&mut self, uuid: Uuid, path: PathBuf, kind: &str) -> Result<(), KindFileError> {
        if let Some(first) = self.files.get(&uuid) {
            return Err(KindFileError::Duplicate {
                uuid,
                first: first.path.clone(),
                second: path,
            });
        }
        let kind = kind.to_owned();
        self.files.insert(uuid, OwnFile { path, kind });
        Ok(())
    }

    /// The path of the file of kind `kind` with this UUID.
    pub fn resolve(&self, uuid: Uuid, kind: &str) -> Result<&Path, KindFileError> {
        let file = self
            .files
            .get(&uuid)
            .ok_or_else(|| KindFileError::Unknown {
                uuid,
                kind: kind.to_owned(),
            })?;
        if file.kind != kind {
            return Err(KindFileError::WrongKind {
                uuid,
                path: file.path.clone(),
                found: file.kind.clone(),
                expected: kind.to_owned(),
            });
        }
        Ok(&file.path)
    }

    /// The path of the file of any of these kinds with this UUID.
    pub fn path(&self, uuid: Uuid) -> Option<&Path> {
        self.files.get(&uuid).map(|file| file.path.as_path())
    }

    /// The UUID the file at `path` stores, when it is one of these files.
    pub fn uuid(&self, path: &Path) -> Option<Uuid> {
        self.files
            .iter()
            .find(|(_, file)| file.path == path)
            .map(|(uuid, _)| *uuid)
    }

    /// Every file of kind `kind`, with its UUID, in UUID order.
    pub fn of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = (Uuid, &'a Path)> + 'a {
        self.files
            .iter()
            .filter(move |(_, file)| file.kind == kind)
            .map(|(uuid, file)| (*uuid, file.path.as_path()))
    }

    /// The file's path, or its UUID when no file has it, for messages.
    pub fn describe(&self, uuid: Uuid) -> String {
        self.files
            .get(&uuid)
            .map_or_else(|| uuid.to_string(), |file| file.path.display().to_string())
    }
}

/// The ID of the kind whose patterns match `path`, when its documents
/// store their own file UUID. A `.uid` sidecar carries a UUID too, but it
/// is the UUID of the file beside it, which [`super::files::FileIndex`]
/// resolves.
fn own_uuid_kind<'a>(registry: &'a KindRegistry, path: &Path) -> Option<&'a str> {
    registry
        .patterned(path)
        .filter(|kind| kind.carries_file_uuid())
        .filter(|kind| {
            kind.id() != <super::files::FileIdentity as crate::kinds::EngineKind>::ID.as_str()
        })
        .map(|kind| kind.id())
}

/// The UUID a current file of kind `kind` stores.
fn stored_uuid(text: &str, kind: &str) -> Option<Uuid> {
    let value = crate::json_text::parse_value(text.as_bytes()).ok()?;
    if value.get("kind").and_then(serde_json::Value::as_str) != Some(kind) {
        return None;
    }
    Uuid::parse(value.get("uuid")?.as_str()?).ok()
}

#[cfg(test)]
#[path = "kind_files_tests.rs"]
mod tests;

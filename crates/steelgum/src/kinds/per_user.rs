//! Loading per-user files: settings, recent projects, review flags, player
//! bindings, playtest run history and the agent activity log.
//!
//! These files live in one person's state or config folder, outside every
//! project, so `steelgum --upgrade-project` cannot reach them. Their owner
//! reads them through [`load`]: an older file is upgraded through its kind's
//! migrations, written back at once and reported, never kept upgraded only
//! in memory. A newer file is an error (see `docs/data-formats.md`).

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::{HeaderError, Kind, KindContext, KindError};
use crate::identity::Uuid;

/// Why a per-user file could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum PerUserError {
    /// A newer Steelgum wrote the file. It is left as it is.
    #[error("{} was written by a newer Steelgum", path.display())]
    Newer { path: PathBuf, source: KindError },
    #[error("{} is not a valid file of its kind", path.display())]
    Invalid { path: PathBuf, source: KindError },
    #[error("{} is not a valid file of its kind", path.display())]
    Decode {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("could not encode the upgraded {}", path.display())]
    Encode {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("could not write the upgraded {} back", path.display())]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// A per-user document at its kind's current version.
#[derive(Debug)]
pub struct Loaded<T> {
    pub document: T,
    /// What the owner tells the person when the file was upgraded and
    /// written back. It is already in the log.
    pub notice: Option<String>,
}

/// Load the per-user document `value` read from `path`.
///
/// An older document is upgraded, checked, and written back at once as
/// `encode` gives it, through [`crate::file_edit::replace_local_state`]. The
/// upgrade is logged and returned as a notice for the editor, CLI or MCP
/// output.
pub fn load<T: DeserializeOwned>(
    kind: &Kind,
    path: &Path,
    value: Value,
    encode: impl FnOnce(&T) -> serde_json::Result<Vec<u8>>,
) -> Result<Loaded<T>, PerUserError> {
    load_with(kind, path, value, None, encode)
}

/// [`load`] for a per-user file that names records of one project, such as
/// a player's bindings keyed by the game's input action UUIDs. Its
/// migration steps derive those UUIDs from `project`, as the project
/// upgrade derived the records' own.
pub fn load_in_project<T: DeserializeOwned>(
    kind: &Kind,
    path: &Path,
    value: Value,
    project: Uuid,
    encode: impl FnOnce(&T) -> serde_json::Result<Vec<u8>>,
) -> Result<Loaded<T>, PerUserError> {
    load_with(kind, path, value, Some(project), encode)
}

fn load_with<T: DeserializeOwned>(
    kind: &Kind,
    path: &Path,
    value: Value,
    project: Option<Uuid>,
    encode: impl FnOnce(&T) -> serde_json::Result<Vec<u8>>,
) -> Result<Loaded<T>, PerUserError> {
    let invalid = |source| PerUserError::Invalid {
        path: path.to_owned(),
        source,
    };
    let stored = kind.stored_version(&value).map_err(invalid)?;
    if stored > kind.version() {
        return Err(PerUserError::Newer {
            path: path.to_owned(),
            source: kind.header(&HeaderError::Newer {
                kind: kind.id().to_owned(),
                version: stored,
                current: kind.version(),
            }),
        });
    }
    let upgraded = kind
        .upgrade_per_user(value, &context(path), project)
        .map_err(invalid)?;
    let document: T =
        serde_json::from_value(upgraded.value).map_err(|source| PerUserError::Decode {
            path: path.to_owned(),
            source,
        })?;
    let Some(from) = upgraded.migrated_from else {
        return Ok(Loaded {
            document,
            notice: None,
        });
    };
    let bytes = encode(&document).map_err(|source| PerUserError::Encode {
        path: path.to_owned(),
        source,
    })?;
    crate::file_edit::replace_local_state(path, &bytes).map_err(|source| PerUserError::Write {
        path: path.to_owned(),
        source,
    })?;
    let notice = format!(
        "Upgraded {} from {} version {from} to version {}",
        path.display(),
        kind.id(),
        kind.version()
    );
    steelgum_platform::log::info(&notice);
    Ok(Loaded {
        document,
        notice: Some(notice),
    })
}

/// A per-user file's context: its folder stands in for the project root.
fn context(path: &Path) -> KindContext<'_> {
    KindContext {
        root: path.parent().unwrap_or(path),
        document: path.file_name().map_or(path, Path::new),
        named_files: crate::kinds::NamedFiles::Check,
    }
}

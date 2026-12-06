//! File identity: the `.uid` sidecars that give project files a UUID.
//!
//! Steelgum's own JSON formats keep their UUID inside the file: scenes, the
//! manifest, clips and preview models. Any other file that authored data
//! refers to, such as a PNG texture or a GLB model, gets a sidecar beside
//! it: `color.png` has `color.png.uid`, a file of kind
//! `steelgum.file-identity` that holds the UUID. References to the file
//! store that UUID, and [`FileIndex`] turns it back into the path.
//!
//! Only referenced files get a sidecar, when a tool first makes them
//! referenceable ([`identify`]) or the format migration derives one
//! ([`derive`]). [`adopt_files`] mints sidecars for every file in a folder.
//! A sidecar may also hold the file's [`Provenance`], which
//! [`set_provenance`] writes. See `docs/data-formats.md`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::Uuid;
use crate::kinds::{
    self, EngineKind, EngineKindsError, KindContext, KindError, Location, Problem, Scope, Unheaded,
};
use crate::project::{ProjectError, resolve_project_path, validate_relative};
use steelgum_platform::error_chain::ErrorChain;

mod derived;
mod provenance;

pub use derived::{DerivedSidecar, create_derived, needed_sidecars, remove_derived};

pub use provenance::{IsoDate, Licence, Provenance, ProvenanceError};

/// The suffix a sidecar adds to its file's name.
pub const SIDECAR_SUFFIX: &str = ".uid";
pub const FILE_IDENTITY_VERSION: u32 = 1;
/// The record kind in the name a migration derives a file UUID from,
/// `steelgum/file/PATH`.
const DERIVED_KIND: &str = "file";
/// Name endings of Steelgum's own formats found anywhere in a project.
const OWN_FORMAT_SUFFIXES: [&str; 2] = [crate::animation::CLIP_EXTENSION, ".preview.json"];
/// A folder whose `.json` files are preview models, wherever it is.
const PREVIEW_FOLDER: &str = "previews";
/// Project-level folders whose `.json` files are Steelgum's own formats.
const OWN_FORMAT_FOLDERS: [&str; 2] = ["scenes", crate::playtest::ROUTE_DIRECTORY];

/// A `.uid` sidecar: the identity of the file beside it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileIdentity {
    /// Always `steelgum.file-identity`.
    pub kind: String,
    pub version: u32,
    /// The UUID of the file beside the sidecar. Tools mint it when the file
    /// first becomes referenceable, and it never changes.
    pub uuid: Uuid,
    /// Where the file came from and the licence it is used under. Tools
    /// write it. A file adopted without one still loads.
    // Absent rather than `null` when there is none, so the schema names
    // the provenance object alone and its problems point inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Provenance")]
    pub provenance: Option<Provenance>,
}

impl EngineKind for FileIdentity {
    const ID: &'static str = "steelgum.file-identity";
    const VERSION: u32 = FILE_IDENTITY_VERSION;
    const LABEL: &'static str = "File identity";
    const DESCRIPTION: &'static str = "The UUID of the project file beside this `.uid` sidecar, such as a PNG texture or a GLB model, and optionally its provenance: source, author, SPDX licence, purchase and import date. Authored data refers to the file by this UUID. Tools write sidecars; never write, edit or copy one by hand.";
    const LOCATION: Location = Location::Patterns(&["**/*.uid"]);
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;

    /// The file the sidecar names must exist, and must not be a Steelgum
    /// format that keeps its UUID inside the file. Provenance text fields
    /// must say something.
    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        if let Some(Err(error)) = self.provenance.as_ref().map(Provenance::check) {
            return vec![Problem {
                pointer: "/provenance".into(),
                message: ErrorChain(&error).to_string(),
            }];
        }
        let problem = |message: String| {
            vec![Problem {
                pointer: String::new(),
                message,
            }]
        };
        let Some(file) = sidecar_target(context.document) else {
            return problem(format!(
                "a file identity sidecar is named after its file, ending in {SIDECAR_SUFFIX}"
            ));
        };
        match resolve_project_path(context.root, &file) {
            Ok(resolved) if resolved.is_file() => {}
            _ => {
                return problem(format!(
                    "orphan sidecar: {} is missing. Move or delete a file together with its sidecar",
                    file.display()
                ));
            }
        }
        if own_format(&file) {
            return problem(format!(
                "{} keeps its UUID inside the file, so it needs no sidecar. Delete the sidecar",
                file.display()
            ));
        }
        Vec::new()
    }

    /// A sidecar travels with the file beside it, which its owner copies; it names no other file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

impl FileIdentity {
    fn new(uuid: Uuid, provenance: Option<Provenance>) -> Self {
        Self {
            kind: Self::ID.to_owned(),
            version: Self::VERSION,
            uuid,
            provenance,
        }
    }

    /// The sidecar text every tool writes.
    pub fn to_text(&self) -> Result<String, serde_json::Error> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        Ok(text)
    }
}

#[derive(Debug, Error)]
pub enum FileIdentityError {
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    EngineKinds(#[from] EngineKindsError),
    #[error("could not read {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not parse {path}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("{path} is not a valid sidecar")]
    Invalid { path: PathBuf, source: KindError },
    #[error(
        "{first} and {second} have the same UUID {uuid}. A copied file needs its own identity: delete the copy's sidecar and adopt the copy again"
    )]
    Duplicate {
        uuid: Uuid,
        first: PathBuf,
        second: PathBuf,
    },
    #[error("{0} is not a file in the project")]
    NotAFile(PathBuf),
    #[error("{0} is not a folder in the project")]
    NotAFolder(PathBuf),
    #[error("{0} keeps its UUID inside the file, so it gets no sidecar")]
    OwnFormat(PathBuf),
    #[error("no project file has the UUID {0}: its sidecar is missing or was never written")]
    Unknown(Uuid),
    #[error("{0} appeared while its sidecar was being written. Run the command again")]
    Raced(PathBuf),
    #[error("{0} changed since it was read. Run the command again")]
    Stale(PathBuf),
    #[error("the provenance is invalid")]
    Provenance(#[from] ProvenanceError),
    #[error("could not write {path}")]
    Write { path: PathBuf, source: io::Error },
}

/// The sidecar of a file: its path with [`SIDECAR_SUFFIX`] added.
pub fn sidecar_path(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(SIDECAR_SUFFIX);
    PathBuf::from(name)
}

/// The file a sidecar path names, or `None` when it is not a sidecar path.
pub fn sidecar_target(sidecar: &Path) -> Option<PathBuf> {
    let name = sidecar
        .file_name()?
        .to_str()?
        .strip_suffix(SIDECAR_SUFFIX)?;
    (!name.is_empty()).then(|| sidecar.with_file_name(name))
}

fn is_sidecar(path: &Path) -> bool {
    sidecar_target(path).is_some()
}

/// The UUID the format migration gives a file that is referenced before it
/// has a sidecar, from the project UUID and the file's project-relative
/// path, as `steelgum/file/PATH`. Every branch derives the same UUID.
pub fn derive(project: Uuid, file: &Path) -> Uuid {
    Uuid::derive(project, DERIVED_KIND, None, &slash_path(file))
}

/// The UUID in the sidecar of the project file `file`, or `None` when the
/// file has no sidecar.
pub fn read(root: &Path, file: &Path) -> Result<Option<Uuid>, FileIdentityError> {
    Ok(read_identity(root, file)?.map(|(identity, _)| identity.uuid))
}

/// The provenance in the sidecar of the project file `file`, or `None`
/// when the file has no sidecar or its sidecar records none.
pub fn provenance(root: &Path, file: &Path) -> Result<Option<Provenance>, FileIdentityError> {
    Ok(read_identity(root, file)?.and_then(|(identity, _)| identity.provenance))
}

/// The sidecar of the project file `file` and its text, or `None` when the
/// file has none.
fn read_identity(
    root: &Path,
    file: &Path,
) -> Result<Option<(FileIdentity, String)>, FileIdentityError> {
    validate_relative(file)?;
    let sidecar = sidecar_path(file);
    let text = match std::fs::read_to_string(root.join(&sidecar)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(FileIdentityError::Read {
                path: sidecar,
                source,
            });
        }
    };
    let identity = load_sidecar(root, &sidecar, &text)?;
    Ok(Some((identity, text)))
}

/// Record where the project file `file` came from in its sidecar, and
/// return its UUID. A file without a sidecar gets one with a new UUID; an
/// existing sidecar keeps its UUID and its provenance is replaced. The
/// sidecar is replaced only if it still holds the text that was read.
pub fn set_provenance(
    root: &Path,
    file: &Path,
    provenance: Provenance,
) -> Result<Uuid, FileIdentityError> {
    provenance.check()?;
    let Some((identity, text)) = read_identity(root, file)? else {
        let resolved = adoptable(root, file)?;
        let identity = FileIdentity::new(Uuid::mint(), Some(provenance));
        if write_sidecar(&resolved, &identity)? {
            return Ok(identity.uuid);
        }
        return Err(FileIdentityError::Raced(sidecar_path(file)));
    };
    let sidecar = sidecar_path(file);
    let uuid = identity.uuid;
    let changed = FileIdentity::new(uuid, Some(provenance));
    let failed = |source| FileIdentityError::Write {
        path: sidecar.clone(),
        source,
    };
    let changed = changed
        .to_text()
        .map_err(|error| failed(io::Error::other(ErrorChain(&error).to_string())))?;
    let target = resolve_project_path(root, &sidecar)?;
    let replaced = crate::file_edit::replace_unchanged(
        &root.join(&sidecar),
        &target,
        text.as_bytes(),
        changed.as_bytes(),
    )
    .map_err(failed)?;
    if !replaced {
        return Err(FileIdentityError::Stale(sidecar));
    }
    Ok(uuid)
}

/// A file with its UUID, and whether this call wrote its sidecar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Identified {
    pub file: PathBuf,
    pub uuid: Uuid,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub created: bool,
}

/// The UUID of the project file `file`, writing its sidecar with a new
/// UUID when it has none. Tools call it when a file becomes referenceable,
/// such as when a material names a texture.
pub fn identify(root: &Path, file: &Path) -> Result<Identified, FileIdentityError> {
    let found = |uuid, created| Identified {
        file: file.to_owned(),
        uuid,
        created,
    };
    if let Some(uuid) = read(root, file)? {
        return Ok(found(uuid, false));
    }
    let resolved = adoptable(root, file)?;
    let uuid = Uuid::mint();
    if write_sidecar(&resolved, &FileIdentity::new(uuid, None))? {
        return Ok(found(uuid, true));
    }
    // Another tool wrote the sidecar since it was read: use its UUID.
    read(root, file)?
        .map(|uuid| found(uuid, false))
        .ok_or_else(|| FileIdentityError::Raced(sidecar_path(file)))
}

/// The canonical path of a project file that may get a sidecar.
fn adoptable(root: &Path, file: &Path) -> Result<PathBuf, FileIdentityError> {
    let resolved = resolve_project_path(root, file)?;
    if !resolved.is_file() || is_sidecar(file) {
        return Err(FileIdentityError::NotAFile(file.to_owned()));
    }
    if own_format(file) || own_kind(&resolved)? {
        return Err(FileIdentityError::OwnFormat(file.to_owned()));
    }
    Ok(resolved)
}

/// Create the sidecar of the canonical file `resolved`. Returns `false`,
/// writing nothing, when a sidecar already exists.
fn write_sidecar(resolved: &Path, identity: &FileIdentity) -> Result<bool, FileIdentityError> {
    let path = sidecar_path(resolved);
    let failed = |source| FileIdentityError::Write {
        path: path.clone(),
        source,
    };
    let text = identity
        .to_text()
        .map_err(|error| failed(io::Error::other(ErrorChain(&error).to_string())))?;
    crate::file_edit::create_new(&path, text.as_bytes()).map_err(failed)
}

fn load_sidecar(
    root: &Path,
    sidecar: &Path,
    text: &str,
) -> Result<FileIdentity, FileIdentityError> {
    let value = serde_json::from_str(text).map_err(|source| FileIdentityError::Parse {
        path: sidecar.to_owned(),
        source,
    })?;
    let context = KindContext {
        root,
        document: sidecar,
        named_files: kinds::NamedFiles::Check,
    };
    kinds::load(value, &context).map_err(|source| FileIdentityError::Invalid {
        path: sidecar.to_owned(),
        source,
    })
}

/// Every sidecar in a project: which file each UUID names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileIndex {
    files: BTreeMap<Uuid, PathBuf>,
}

impl FileIndex {
    /// Read every sidecar in the project at `root`. An invalid or orphaned
    /// sidecar, or two with one UUID, is an error.
    pub fn load(root: &Path) -> Result<Self, FileIdentityError> {
        let mut files = BTreeMap::new();
        for sidecar in project_files(root, Path::new(""))? {
            let Some(file) = sidecar_target(&sidecar) else {
                continue;
            };
            let text = std::fs::read_to_string(root.join(&sidecar)).map_err(|source| {
                FileIdentityError::Read {
                    path: sidecar.clone(),
                    source,
                }
            })?;
            let uuid = load_sidecar(root, &sidecar, &text)?.uuid;
            if let Some(first) = files.insert(uuid, file.clone()) {
                return Err(FileIdentityError::Duplicate {
                    uuid,
                    first,
                    second: file,
                });
            }
        }
        Ok(Self { files })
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

/// What [`adopt_files`] did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Adoption {
    pub folder: PathBuf,
    pub dry_run: bool,
    /// Files that got a sidecar. In a dry run their UUIDs are provisional:
    /// a real run mints others.
    pub adopted: Vec<Identified>,
    /// Files that already had a sidecar.
    pub identified: usize,
    /// Steelgum files that keep their UUID inside the file.
    pub own_format: Vec<PathBuf>,
}

/// Mint a sidecar for every file in the project folder `folder`, and the
/// folders below it, that has none. Sidecars, hidden files and Steelgum's
/// own formats are skipped. Every sidecar in the project is checked first,
/// so nothing is written into a project whose identities are broken. A dry
/// run writes nothing.
pub fn adopt_files(
    root: &Path,
    folder: &Path,
    dry_run: bool,
) -> Result<Adoption, FileIdentityError> {
    let index = FileIndex::load(root)?;
    let whole_project = folder.as_os_str().is_empty() || folder == Path::new(".");
    let folder = if whole_project {
        PathBuf::new()
    } else {
        if !resolve_project_path(root, folder)?.is_dir() {
            return Err(FileIdentityError::NotAFolder(folder.to_owned()));
        }
        folder.to_owned()
    };
    let mut adoption = Adoption {
        folder: folder.clone(),
        dry_run,
        adopted: Vec::new(),
        identified: 0,
        own_format: Vec::new(),
    };
    for file in project_files(root, &folder)? {
        if is_sidecar(&file) {
            continue;
        }
        if index.uuid(&file).is_some() {
            adoption.identified += 1;
            continue;
        }
        let resolved = match adoptable(root, &file) {
            Ok(resolved) => resolved,
            Err(FileIdentityError::OwnFormat(file)) => {
                adoption.own_format.push(file);
                continue;
            }
            Err(error) => return Err(error),
        };
        let uuid = Uuid::mint();
        if !dry_run && !write_sidecar(&resolved, &FileIdentity::new(uuid, None))? {
            return Err(FileIdentityError::Raced(sidecar_path(&file)));
        }
        adoption.adopted.push(Identified {
            file,
            uuid,
            created: !dry_run,
        });
    }
    Ok(adoption)
}

/// Whether a project-relative path is one of Steelgum's own formats by its
/// name or place: those keep their UUID inside the file.
fn own_format(file: &Path) -> bool {
    let name = file.to_string_lossy();
    if OWN_FORMAT_SUFFIXES
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        return true;
    }
    if file.extension().is_none_or(|extension| extension != "json") {
        return false;
    }
    let parent = file
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    let in_previews = parent
        .and_then(Path::file_name)
        .is_some_and(|name| name == PREVIEW_FOLDER);
    let in_own_folder = parent
        .and_then(|parent| parent.components().next())
        .is_some_and(|top| {
            OWN_FORMAT_FOLDERS
                .iter()
                .any(|folder| top.as_os_str() == *folder)
        });
    let fixed = [
        crate::project::MANIFEST_FILE,
        crate::materials::MATERIALS_FILE,
    ]
    .iter()
    .any(|fixed| file == Path::new(fixed));
    in_previews || in_own_folder || fixed
}

/// Whether a JSON file's header names a registered kind, wherever it is.
fn own_kind(resolved: &Path) -> Result<bool, FileIdentityError> {
    if resolved
        .extension()
        .is_none_or(|extension| extension != "json")
    {
        return Ok(false);
    }
    let text = std::fs::read_to_string(resolved).map_err(|source| FileIdentityError::Read {
        path: resolved.to_owned(),
        source,
    })?;
    // A JSON file that does not parse, or has no header, is game data.
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(false);
    };
    Ok(kinds::engine()?.identify(&value).is_ok())
}

/// Every file in `folder` and the folders below it, project-relative and
/// sorted. Hidden files and folders and the folders no project scan reads,
/// such as `target`, are left out. Links are not followed.
pub(crate) fn project_files(root: &Path, folder: &Path) -> Result<Vec<PathBuf>, FileIdentityError> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        let listing = |source| FileIdentityError::Read {
            path: folder.clone(),
            source,
        };
        for entry in std::fs::read_dir(root.join(&folder)).map_err(listing)? {
            let entry = entry.map_err(listing)?;
            let kind = entry.file_type().map_err(listing)?;
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.')
                || crate::references::code::SKIPPED_FOLDERS
                    .iter()
                    .any(|skipped| name == *skipped)
            {
                continue;
            }
            let path = folder.join(&name);
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// A project-relative path with `/` separators, as authored data writes it.
pub(crate) fn slash_path(path: &Path) -> String {
    let parts: Vec<_> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    parts.join("/")
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;

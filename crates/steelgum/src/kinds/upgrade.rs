//! The project upgrade: the one operation that raises every authored file
//! of a project to its kind's current version, as one reviewable change.
//!
//! [`upgrade_project`] reads the manifest first, because its `uuid` is the
//! namespace of every UUID a migration step derives, and refuses a project
//! whose `.uid` sidecars are orphaned or broken, then finds every file
//! of a registered authored kind by the kind's location, runs each older
//! file's migration chain, checks every result with [`Kind::load`] and the
//! project-wide identity rules, and writes the changed files in one
//! stale-checked [`crate::file_edit::replace_many`] batch together with the
//! `.uid` sidecars the migrated file references need. A dry run returns the
//! same plan and writes nothing. `steelgum --upgrade-project`, the MCP tool
//! `steelgum_upgrade_project` and the editor command `project.upgrade` all
//! call it. See `docs/data-formats.md`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use super::{
    Kind, KindContext, KindError, LabelIndex, Location, MigrationContext, NamedFiles, SiteRole,
};
use crate::identity::Uuid;
use crate::identity::files::{self, DerivedSidecar, FileIdentityError, FileIndex};
use crate::references::IdKind;
use steelgum_platform::error_chain::ErrorChain;

mod discover;
mod ledger;

pub use ledger::LEDGER_FILE;

/// What the upgrade did, or in a dry run would do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectUpgrade {
    pub dry_run: bool,
    /// Every file raised to a newer version, in path order.
    pub files: Vec<UpgradedFile>,
    /// Sidecars written so migrated references find their files.
    pub sidecars: Vec<DerivedSidecar>,
    /// Files of a registered kind already at the current version.
    pub current: usize,
}

impl ProjectUpgrade {
    /// Whether the project was already current: nothing to write.
    pub fn is_current(&self) -> bool {
        self.files.is_empty() && self.sidecars.is_empty()
    }
}

/// One file the upgrade raises.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UpgradedFile {
    pub path: PathBuf,
    pub kind: String,
    pub from: u32,
    pub to: u32,
    /// Records in the file that the upgrade gave a UUID.
    pub new_uuids: usize,
}

#[derive(Debug, Error)]
pub enum UpgradeError {
    #[error("{} has no steelgum.json, so it is not a Steelgum project", root.display())]
    NotAProject { root: PathBuf },
    #[error(
        "steelgum.json has no project \"uuid\", so no record UUID can be derived. Commit a project UUID first (docs/data-formats.md, step P1)"
    )]
    NoProjectUuid,
    #[error("steelgum.json: {reason}")]
    Manifest { reason: String },
    #[error("could not read {path}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is not valid JSON")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("could not upgrade {path}")]
    Kind { path: PathBuf, source: KindError },
    #[error("the upgraded {path} is not valid")]
    Invalid { path: PathBuf, source: KindError },
    #[error("{path} is found as both {first} and {second}")]
    TwoKinds {
        path: PathBuf,
        first: String,
        second: String,
    },
    #[error("UUID {uuid} names a record in {first} and in {second} after the upgrade")]
    DuplicateUuid {
        uuid: Uuid,
        first: String,
        second: String,
    },
    #[error("could not list the project's files")]
    Files { source: FileIdentityError },
    #[error("could not list the project's scenes")]
    Scenes {
        source: crate::scene_links::LinkError,
    },
    #[error(
        "the project has broken .uid sidecars. Move or delete each file together with its sidecar, then upgrade"
    )]
    BrokenSidecars { source: FileIdentityError },
    #[error("could not write a file identity sidecar")]
    Sidecar { source: FileIdentityError },
    #[error("the game ledger {LEDGER_FILE}: {reason}")]
    Ledger { reason: String },
    #[error("could not write the upgraded files")]
    Write {
        source: crate::file_edit::ReplaceError,
    },
    #[error(transparent)]
    Kinds(#[from] super::EngineKindsError),
}

/// One file of the plan, with its text before and after.
struct Planned {
    file: UpgradedFile,
    original: String,
    text: String,
}

/// Raise every authored file of the project at `root` to its kind's
/// current version. A dry run plans and checks everything and writes
/// nothing. A second run finds nothing to do.
pub fn upgrade_project(root: &Path, dry_run: bool) -> Result<ProjectUpgrade, UpgradeError> {
    let registry = super::engine()?;
    let manifest_path = Path::new(crate::project::MANIFEST_FILE);
    let Some(manifest_text) = read_optional(root, manifest_path)? else {
        return Err(UpgradeError::NotAProject {
            root: root.to_owned(),
        });
    };
    let manifest_value = parse(manifest_path, &manifest_text)?;
    let project = project_uuid(&manifest_value)?;
    // A broken sidecar is refused before anything is planned: the upgrade
    // derives sidecars from this index, so it must hold every file. Sidecars
    // have one version so far; a second one must be migrated before this.
    let index = FileIndex::load(root).map_err(|source| UpgradeError::BrokenSidecars { source })?;
    let manifest_kind = super::engine_kind::<crate::project::ProjectManifest>()?;
    let mut plan = Vec::new();
    let mut current = 0;
    let none = LabelIndex::default();
    let manifest = upgrade_value(manifest_kind, manifest_path, manifest_value, project, &none)?;
    let mut documents = vec![(manifest_kind, manifest_path.to_owned(), manifest.0.clone())];
    record(
        &mut plan,
        &mut current,
        manifest_path,
        manifest_text,
        manifest_kind,
        manifest,
    )?;
    // Scenes go first: other files name their objects by label, and their
    // steps look each label up in the upgraded scenes.
    let (scenes, others): (Vec<_>, Vec<_>) =
        discover::authored_files(root, registry, &documents[0].2)?
            .into_iter()
            .partition(|found| found.kind.location() == Location::Scenes);
    let mut labels = LabelIndex::default();
    for (pass, files) in [scenes, others].into_iter().enumerate() {
        for found in files {
            let Some(text) = read_optional(root, &found.path)? else {
                continue;
            };
            let value = parse(&found.path, &text)?;
            let upgraded = upgrade_value(found.kind, &found.path, value, project, &labels)?;
            documents.push((found.kind, found.path.clone(), upgraded.0.clone()));
            record(
                &mut plan,
                &mut current,
                &found.path,
                text,
                found.kind,
                upgraded,
            )?;
        }
        if pass == 0 {
            labels = scene_labels(&documents);
        }
    }
    for (kind, path, value) in &documents {
        check(root, kind, path, value)?;
    }
    check_unique_records(&documents)?;
    let sidecars = files::needed_sidecars(root, &index, project, &file_references(&documents))
        .map_err(|source| UpgradeError::Sidecar { source })?;
    if let Some(ledger) = ledger::plan(root)? {
        plan.push(ledger);
    }
    let upgrade = ProjectUpgrade {
        dry_run,
        files: plan.iter().map(|planned| planned.file.clone()).collect(),
        sidecars,
        current,
    };
    if !dry_run && !upgrade.is_current() {
        write(root, &plan, &upgrade.sidecars)?;
        steelgum_platform::log::info(format_args!(
            "Upgraded {} file(s) of {} and wrote {} sidecar(s)",
            upgrade.files.len(),
            root.display(),
            upgrade.sidecars.len()
        ));
    }
    Ok(upgrade)
}

/// A document raised to its current version, with the version it had.
type Raised = (Value, u32);

fn upgrade_value(
    kind: &Kind,
    path: &Path,
    value: Value,
    project: Uuid,
    labels: &LabelIndex,
) -> Result<Raised, UpgradeError> {
    let failed = |source| UpgradeError::Kind {
        path: path.to_owned(),
        source,
    };
    let stored = kind.stored_version(&value).map_err(failed)?;
    let context = MigrationContext::in_project(path, project).with_labels(labels);
    let upgraded = kind.upgrade(value, &context).map_err(failed)?;
    Ok((upgraded.value, stored))
}

/// Add a raised document to the plan, or count it as current.
fn record(
    plan: &mut Vec<Planned>,
    current: &mut usize,
    path: &Path,
    original: String,
    kind: &Kind,
    (value, from): Raised,
) -> Result<(), UpgradeError> {
    if from == kind.version() {
        *current += 1;
        return Ok(());
    }
    let text = kind
        .write_text(&original, &value)
        .map_err(|source| UpgradeError::Kind {
            path: path.to_owned(),
            source,
        })?;
    let before = crate::json_text::parse_value(original.as_bytes()).map_err(|source| {
        UpgradeError::Parse {
            path: path.to_owned(),
            source,
        }
    })?;
    let new_uuids = kind
        .identity_sites(&value)
        .iter()
        .filter(|site| site.role == SiteRole::Record)
        .filter(|site| before.pointer(&format!("{}/uuid", site.pointer)).is_none())
        .count();
    plan.push(Planned {
        file: UpgradedFile {
            path: path.to_owned(),
            kind: kind.id().to_owned(),
            from,
            to: kind.version(),
            new_uuids,
        },
        original,
        text,
    });
    Ok(())
}

/// The whole upgraded document must load. Files it names are not opened:
/// the sidecars they need are written with the upgrade.
fn check(root: &Path, kind: &Kind, path: &Path, value: &Value) -> Result<(), UpgradeError> {
    let context = KindContext {
        root,
        document: path,
        named_files: NamedFiles::Skip,
    };
    kind.load(value.clone(), &context)
        .map(|_| ())
        .map_err(|source| UpgradeError::Invalid {
            path: path.to_owned(),
            source,
        })
}

/// No UUID may name two records anywhere in the project.
fn check_unique_records(documents: &[(&Kind, PathBuf, Value)]) -> Result<(), UpgradeError> {
    let mut seen: BTreeMap<Uuid, String> = BTreeMap::new();
    for (kind, path, value) in documents {
        for site in kind.identity_sites(value) {
            if site.role != SiteRole::Record {
                continue;
            }
            let pointer = format!("{}/uuid", site.pointer);
            let Some(uuid) = value
                .pointer(&pointer)
                .and_then(Value::as_str)
                .and_then(|text| Uuid::parse(text).ok())
            else {
                continue;
            };
            let place = format!("{}{pointer}", path.display());
            if let Some(first) = seen.insert(uuid, place.clone()) {
                return Err(UpgradeError::DuplicateUuid {
                    uuid,
                    first,
                    second: place,
                });
            }
        }
    }
    Ok(())
}

/// The object and group labels of every upgraded scene.
fn scene_labels(documents: &[(&Kind, PathBuf, Value)]) -> LabelIndex {
    let mut labels = LabelIndex::default();
    for (kind, path, value) in documents {
        if kind.location() != Location::Scenes {
            continue;
        }
        for site in kind.identity_sites(value) {
            if site.role != SiteRole::Record || site.kind != IdKind::Object {
                continue;
            }
            if let Some(label) = value
                .pointer(&format!("{}/id", site.pointer))
                .and_then(Value::as_str)
            {
                labels.add(path, label);
            }
        }
    }
    labels
}

/// Every file UUID the documents reference.
fn file_references(documents: &[(&Kind, PathBuf, Value)]) -> Vec<Uuid> {
    let mut found = Vec::new();
    for (kind, _, value) in documents {
        for site in kind.identity_sites(value) {
            if site.role != SiteRole::Reference || site.kind != IdKind::Asset {
                continue;
            }
            if let Some(uuid) = value
                .pointer(&site.pointer)
                .and_then(Value::as_str)
                .and_then(|text| Uuid::parse(text).ok())
            {
                found.push(uuid);
            }
        }
    }
    found
}

/// Write the sidecars, then every changed file in one stale-checked batch.
/// If the batch fails, the sidecars are removed again.
fn write(root: &Path, plan: &[Planned], sidecars: &[DerivedSidecar]) -> Result<(), UpgradeError> {
    let mut written: Vec<&DerivedSidecar> = Vec::new();
    let undo = |written: &[&DerivedSidecar]| {
        for sidecar in written {
            if let Err(error) = files::remove_derived(root, sidecar) {
                steelgum_platform::log::error(format_args!(
                    "Could not remove the sidecar the failed upgrade wrote: {}",
                    ErrorChain(&error)
                ));
            }
        }
    };
    for sidecar in sidecars {
        if let Err(source) = files::create_derived(root, sidecar) {
            undo(&written);
            return Err(UpgradeError::Sidecar { source });
        }
        written.push(sidecar);
    }
    let replacements: Vec<crate::file_edit::Replacement<'_>> = plan
        .iter()
        .map(|planned| crate::file_edit::Replacement {
            path: &planned.file.path,
            expected: planned.original.as_bytes(),
            changed: planned.text.as_bytes(),
        })
        .collect();
    crate::file_edit::replace_many(root, &replacements).map_err(|source| {
        undo(&written);
        UpgradeError::Write { source }
    })
}

fn project_uuid(manifest: &Value) -> Result<Uuid, UpgradeError> {
    let text = manifest
        .get("uuid")
        .and_then(Value::as_str)
        .ok_or(UpgradeError::NoProjectUuid)?;
    Uuid::parse(text).map_err(|error| UpgradeError::Manifest {
        reason: format!("its \"uuid\" is not valid: {}", ErrorChain(&error)),
    })
}

fn read_optional(root: &Path, path: &Path) -> Result<Option<String>, UpgradeError> {
    match std::fs::read_to_string(root.join(path)) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(UpgradeError::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

fn parse(path: &Path, text: &str) -> Result<Value, UpgradeError> {
    crate::json_text::parse_value(text.as_bytes()).map_err(|source| UpgradeError::Parse {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
#[path = "upgrade_tests.rs"]
mod tests;

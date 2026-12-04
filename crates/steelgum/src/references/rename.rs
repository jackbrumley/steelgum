//! Rename an object, group or material ID and every typed reference to it in
//! one validated edit across scenes, `steelgum.json`, `materials.json` and
//! playtest routes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::files::ProjectFiles;
use super::{IdKind, Reference, ReferenceError, scan, token, untyped};
use crate::json_patch::{self, PatchOp};
use crate::json_text::{Node, Numbers, rewrite};
use crate::playtest::fingerprint;

/// A rename of one ID.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameRequest {
    /// `object` (an object or group) or `material`.
    pub kind: IdKind,
    /// The scene whose object or group to rename. Required for objects.
    #[serde(default)]
    pub scene: Option<PathBuf>,
    pub from: String,
    pub to: String,
    /// The `sha256_before` of each file a dry run planned to change. When
    /// given, every changed file must be listed and unchanged.
    #[serde(default)]
    pub expected: BTreeMap<PathBuf, String>,
    /// Plan and check the rename without writing.
    #[serde(default)]
    pub dry_run: bool,
}

/// One file a rename changes.
#[derive(Clone, Debug, Serialize)]
pub struct FileChange {
    pub file: PathBuf,
    pub sha256_before: String,
    pub sha256_after: String,
    /// The references rewritten, at their pointers before the rename.
    pub changes: Vec<Reference>,
    #[serde(skip)]
    pub before: String,
    #[serde(skip)]
    pub after: String,
}

/// The planned or written rename.
#[derive(Clone, Debug, Serialize)]
pub struct RenamePlan {
    pub kind: IdKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    pub from: String,
    pub to: String,
    pub written: bool,
    pub files: Vec<FileChange>,
    /// Untyped matches in game data, left unchanged for the caller to review.
    pub untyped: Vec<Reference>,
}

/// Plan a rename, check the whole result, and write it unless `dry_run`.
pub fn rename_id(root: &Path, request: &RenameRequest) -> Result<RenamePlan, ReferenceError> {
    check_request(request)?;
    let files = ProjectFiles::load(root)?;
    let (all, scan_problems) = scan::scan(&files);
    let (untyped, data_problems) = untyped::matches(&files, &request.from);
    let problems: Vec<String> = (files.problems.iter())
        .chain(&scan_problems)
        .chain(&data_problems)
        .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
        .collect();
    if !problems.is_empty() {
        return Err(ReferenceError::Unreadable(problems.join("\n")));
    }
    if let Some(scene) = &request.scene
        && !files.scenes.contains_key(scene)
    {
        return Err(invalid(format!("{} is not a scene", scene.display())));
    }
    let named = |id: &str| -> Vec<&Reference> {
        all.iter()
            .filter(|reference| reference.id == id && covers(request, reference))
            .collect()
    };
    if !named(&request.from)
        .iter()
        .any(|reference| reference.kind.is_definition())
    {
        return Err(invalid(format!(
            "{} defines no {:?}",
            place(request),
            request.from
        )));
    }
    if let Some(taken) = named(&request.to)
        .into_iter()
        .find(|reference| reference.kind.is_definition())
    {
        return Err(invalid(format!(
            "{:?} is already a {} in {}",
            request.to,
            taken.label,
            taken.file.display()
        )));
    }
    check_shared(request, &all)?;

    let mut by_file: BTreeMap<PathBuf, Vec<Reference>> = BTreeMap::new();
    for reference in named(&request.from) {
        by_file
            .entry(reference.file.clone())
            .or_default()
            .push(reference.clone());
    }
    let mut renamed = files.clone();
    let mut changes = Vec::new();
    for (file, references) in by_file {
        let before = files
            .text(&file)
            .expect("references come from loaded files");
        let after = rewrite_file(&file, before, &references, &request.to)?;
        renamed.set_text(&file, after.clone());
        changes.push(FileChange {
            sha256_before: fingerprint(before.as_bytes()),
            sha256_after: fingerprint(after.as_bytes()),
            file,
            changes: references,
            before: before.to_owned(),
            after,
        });
    }
    check_result(request, &renamed)?;
    check_expected(request, &changes)?;
    if !request.dry_run {
        write(root, &changes)?;
    }
    Ok(RenamePlan {
        kind: request.kind,
        scene: request.scene.clone(),
        from: request.from.clone(),
        to: request.to.clone(),
        written: !request.dry_run,
        files: changes,
        untyped,
    })
}

fn invalid(message: String) -> ReferenceError {
    ReferenceError::Invalid(message)
}

fn check_request(request: &RenameRequest) -> Result<(), ReferenceError> {
    match (request.kind, &request.scene) {
        (IdKind::Object, None) => {
            return Err(invalid(
                "renaming an object or group needs the scene that holds it".into(),
            ));
        }
        (IdKind::Object, Some(_)) | (IdKind::Material, None) => {}
        (IdKind::Material, Some(_)) => {
            return Err(invalid(
                "materials are shared by every scene, so a material rename takes no scene".into(),
            ));
        }
        (kind, _) => {
            return Err(invalid(format!(
                "renaming {kind:?} IDs is not supported, because game code reads them and Steelgum cannot update it. Rename objects, groups and materials"
            )));
        }
    }
    if !crate::valid_id(&request.to) {
        return Err(invalid(format!(
            "{:?} is not a stable ID: use lowercase ASCII letters, digits, hyphens or underscores",
            request.to
        )));
    }
    if request.from == request.to {
        return Err(invalid("the new ID is the same as the old one".into()));
    }
    Ok(())
}

/// Whether a reference names the ID being renamed: an object in the scene,
/// an object in every scene, or a material.
fn covers(request: &RenameRequest, reference: &Reference) -> bool {
    reference.target == Some(request.kind)
        && (request.kind != IdKind::Object
            || reference.scene.is_none()
            || reference.scene == request.scene)
}

fn place(request: &RenameRequest) -> String {
    match &request.scene {
        Some(scene) => scene.display().to_string(),
        None => crate::materials::MATERIALS_FILE.to_owned(),
    }
}

/// Refuse to rename an entry that applies to every scene, such as an
/// editor-only object, while another scene still uses the old ID.
fn check_shared(request: &RenameRequest, all: &[Reference]) -> Result<(), ReferenceError> {
    if request.kind != IdKind::Object {
        return Ok(());
    }
    let shared = all.iter().any(|reference| {
        reference.id == request.from
            && reference.target == Some(IdKind::Object)
            && reference.scene.is_none()
    });
    let elsewhere = all.iter().find(|reference| {
        reference.id == request.from
            && reference.kind.is_definition()
            && reference.target == Some(IdKind::Object)
            && reference.scene.is_some()
            && reference.scene != request.scene
    });
    if let Some(other) = elsewhere.filter(|_| shared) {
        return Err(invalid(format!(
            "steelgum.json lists {:?} for every scene, and {} also defines it, so renaming it here would change that scene too. Rename it there as well or split the entry first",
            request.from,
            other.file.display()
        )));
    }
    Ok(())
}

/// Rewrite every reference in one file, keeping the rest of its text.
fn rewrite_file(
    file: &Path,
    before: &str,
    references: &[Reference],
    to: &str,
) -> Result<String, ReferenceError> {
    let fail = |message: String| invalid(format!("{}: {message}", file.display()));
    let mut node = Node::parse(before).map_err(|error| fail(error.to_string()))?;
    let ops: Vec<PatchOp> = references
        .iter()
        .map(|reference| {
            if reference.key {
                let (parent, _) = reference
                    .pointer
                    .rsplit_once('/')
                    .expect("a key pointer has a parent");
                PatchOp::Move {
                    from: reference.pointer.clone(),
                    path: format!("{parent}/{}", token(to)),
                }
            } else {
                PatchOp::Replace {
                    path: reference.pointer.clone(),
                    value: serde_json::Value::String(to.to_owned()),
                }
            }
        })
        .collect();
    json_patch::apply(&mut node, &ops).map_err(|error| fail(error.to_string()))?;
    rewrite(before, &node, Numbers::Exact).map_err(|error| fail(error.to_string()))
}

/// Every renamed file must still load, and nothing in scope may name the old ID.
fn check_result(request: &RenameRequest, renamed: &ProjectFiles) -> Result<(), ReferenceError> {
    let (after, problems) = scan::scan(renamed);
    if !problems.is_empty() {
        let list: Vec<_> = problems
            .iter()
            .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
            .collect();
        return Err(invalid(format!(
            "the rename would leave invalid files, so nothing was written:\n{}",
            list.join("\n")
        )));
    }
    if let Some(left) = after
        .iter()
        .find(|reference| reference.id == request.from && covers(request, reference))
    {
        return Err(invalid(format!(
            "{} {} would still name {:?}",
            left.file.display(),
            left.pointer,
            request.from
        )));
    }
    Ok(())
}

fn check_expected(request: &RenameRequest, changes: &[FileChange]) -> Result<(), ReferenceError> {
    if request.expected.is_empty() {
        return Ok(());
    }
    for change in changes {
        if request.expected.get(&change.file) != Some(&change.sha256_before) {
            return Err(ReferenceError::Stale(change.file.clone()));
        }
    }
    Ok(())
}

/// Write every file, or none: each must still hold the text the plan read,
/// and a failure part way puts the files already written back.
fn write(root: &Path, changes: &[FileChange]) -> Result<(), ReferenceError> {
    let mut targets = Vec::with_capacity(changes.len());
    for change in changes {
        let target = crate::project::resolve_project_path(root, &change.file)?;
        let current = std::fs::read(&target).map_err(|source| ReferenceError::Write {
            path: change.file.clone(),
            source,
        })?;
        if current != change.before.as_bytes() {
            return Err(ReferenceError::Stale(change.file.clone()));
        }
        targets.push(target);
    }
    let publish = |change: &FileChange, target: &Path, from: &str, to: &str| {
        crate::file_edit::replace_unchanged(
            &root.join(&change.file),
            target,
            from.as_bytes(),
            to.as_bytes(),
        )
    };
    for (index, (change, target)) in changes.iter().zip(&targets).enumerate() {
        let failure = match publish(change, target, &change.before, &change.after) {
            Ok(true) => continue,
            Ok(false) => ReferenceError::Stale(change.file.clone()),
            Err(source) => ReferenceError::Write {
                path: change.file.clone(),
                source,
            },
        };
        let unrestored: Vec<String> = changes[..index]
            .iter()
            .zip(&targets)
            .filter(|(done, target)| {
                !matches!(publish(done, target, &done.after, &done.before), Ok(true))
            })
            .map(|(done, _)| done.file.display().to_string())
            .collect();
        if unrestored.is_empty() {
            return Err(failure);
        }
        return Err(invalid(format!(
            "{failure}. These files were renamed and could not be put back: {}",
            unrestored.join(", ")
        )));
    }
    Ok(())
}

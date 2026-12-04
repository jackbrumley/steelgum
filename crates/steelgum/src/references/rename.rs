//! Rename an object, group or material ID and every typed reference to it in
//! one validated edit across scenes, `steelgum.json`, `materials.json` and
//! playtest routes. The references come from [`Index::report`], the search
//! `find_references` runs, so the two always agree.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::files::ProjectFiles;
use super::{
    CodeReference, IdKind, Index, Query, Reference, ReferenceError, ReferenceReport, scan, token,
};
use crate::json_patch::{self, PatchOp};
use crate::json_text::{Node, Numbers, rewrite};
use crate::playtest::fingerprint;

/// A rename of one ID.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameRequest {
    /// `object` (an object or group) or `material`.
    pub kind: IdKind,
    /// The scene whose object or group to rename. When omitted, the one
    /// scene that defines `from`; required when several do.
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
    /// Write the rename even though game code spells `from` as a string
    /// literal. The code is left unchanged.
    #[serde(default)]
    pub allow_code_references: bool,
}

/// One value a rename rewrites.
#[derive(Clone, Debug, Serialize)]
pub struct Change {
    /// The reference, at its pointer before the rename.
    #[serde(flatten)]
    pub reference: Reference,
    /// The ID before and after. For a `key` reference, the key is renamed.
    pub old: String,
    pub new: String,
}

/// One file a rename changes.
#[derive(Clone, Debug, Serialize)]
pub struct FileChange {
    pub file: PathBuf,
    pub sha256_before: String,
    pub sha256_after: String,
    pub changes: Vec<Change>,
    #[serde(skip)]
    pub before: String,
    #[serde(skip)]
    pub after: String,
}

/// The planned or written rename.
#[derive(Clone, Debug, Serialize)]
pub struct RenamePlan {
    pub kind: IdKind,
    /// The scene whose object or group is renamed, as given or inferred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    pub from: String,
    pub to: String,
    pub written: bool,
    pub files: Vec<FileChange>,
    /// Untyped matches in game data, left unchanged for the caller to review.
    pub untyped: Vec<Reference>,
    /// Game code lines that spell `from` as a string literal, left unchanged.
    pub code: Vec<CodeReference>,
}

/// Plan a rename, check the whole result, and write it unless `dry_run`.
pub fn rename_id(root: &Path, request: &RenameRequest) -> Result<RenamePlan, ReferenceError> {
    check_request(request)?;
    let index = Index::load(root)?;
    let scene = rename_scene(request, &index)?;
    let query = Query {
        id: request.from.clone(),
        kind: Some(request.kind),
        scene: scene.clone(),
    };
    let report = index.report(&query);
    if !report.problems.is_empty() {
        let problems: Vec<String> = (report.problems.iter())
            .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
            .collect();
        return Err(ReferenceError::Unreadable(problems.join("\n")));
    }
    if report.definitions.is_empty() {
        let place = scene.as_ref().map_or_else(
            || crate::materials::MATERIALS_FILE.to_owned(),
            |scene| scene.display().to_string(),
        );
        return Err(invalid(format!("{place} defines no {:?}", request.from)));
    }
    let taken = Query {
        id: request.to.clone(),
        ..query.clone()
    };
    if let Some(taken) = index.typed(&taken).0.first() {
        return Err(invalid(format!(
            "{:?} is already a {} in {}",
            request.to,
            taken.label,
            taken.file.display()
        )));
    }
    if let Some(scene) = &scene {
        check_shared(request, scene, &index, &report)?;
    }
    check_code(request, &report.code)?;

    let mut by_file: BTreeMap<PathBuf, Vec<Reference>> = BTreeMap::new();
    for reference in report.definitions.iter().chain(&report.references) {
        by_file
            .entry(reference.file.clone())
            .or_default()
            .push(reference.clone());
    }
    let mut renamed = index.files.clone();
    let mut changes = Vec::new();
    for (file, references) in by_file {
        let before = index.files.text(&file).ok_or_else(|| {
            invalid(format!(
                "{} holds a reference but was not loaded",
                file.display()
            ))
        })?;
        let after = rewrite_file(&file, before, &references, &request.to)?;
        renamed.set_text(&file, after.clone());
        changes.push(FileChange {
            sha256_before: fingerprint(before.as_bytes()),
            sha256_after: fingerprint(after.as_bytes()),
            file,
            changes: references
                .into_iter()
                .map(|reference| Change {
                    reference,
                    old: request.from.clone(),
                    new: request.to.clone(),
                })
                .collect(),
            before: before.to_owned(),
            after,
        });
    }
    check_result(&query, &renamed)?;
    check_expected(request, &changes)?;
    if !request.dry_run {
        write(root, &changes)?;
    }
    Ok(RenamePlan {
        kind: request.kind,
        scene,
        from: request.from.clone(),
        to: request.to.clone(),
        written: !request.dry_run,
        files: changes,
        untyped: report.untyped,
        code: report.code,
    })
}

fn invalid(message: String) -> ReferenceError {
    ReferenceError::Invalid(message)
}

fn check_request(request: &RenameRequest) -> Result<(), ReferenceError> {
    match (request.kind, &request.scene) {
        (IdKind::Object, _) | (IdKind::Material, None) => {}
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
    if !crate::identity::valid_label(&request.to) {
        return Err(invalid(format!(
            "{:?} is not a stable ID: use lowercase ASCII letters, digits, hyphens or underscores, not in the shape of a UUID",
            request.to
        )));
    }
    if request.from == request.to {
        return Err(invalid("the new ID is the same as the old one".into()));
    }
    Ok(())
}

/// The scene whose object or group to rename: the one given, or the only
/// scene that defines `from`. `None` for a material.
fn rename_scene(request: &RenameRequest, index: &Index) -> Result<Option<PathBuf>, ReferenceError> {
    if request.kind != IdKind::Object {
        return Ok(None);
    }
    if let Some(scene) = &request.scene {
        if !index.files.scenes.contains_key(scene) {
            return Err(invalid(format!("{} is not a scene", scene.display())));
        }
        return Ok(Some(scene.clone()));
    }
    let defining = defining_scenes(index, &request.from);
    let mut defining = defining.into_iter();
    match (defining.next(), defining.next()) {
        (Some(scene), None) => Ok(Some(scene)),
        (None, _) => Err(invalid(format!(
            "no scene defines an object or group {:?}",
            request.from
        ))),
        (Some(first), Some(second)) => {
            let candidates: Vec<String> = [first, second]
                .into_iter()
                .chain(defining)
                .map(|scene| scene.display().to_string())
                .collect();
            Err(invalid(format!(
                "{:?} is defined in several scenes, so pass the scene to rename it in: {}",
                request.from,
                candidates.join(", ")
            )))
        }
    }
}

/// The scenes that define an object or group `id`.
fn defining_scenes(index: &Index, id: &str) -> BTreeSet<PathBuf> {
    let everywhere = Query {
        id: id.to_owned(),
        kind: Some(IdKind::Object),
        scene: None,
    };
    let (definitions, _) = index.typed(&everywhere);
    definitions
        .into_iter()
        .map(|definition| definition.file)
        .collect()
}

/// Refuse to rename a reference that also names another scene's object of
/// the same ID: an entry for every scene, such as an editor-only object, or
/// a playtest route object in every scene the route reaches.
fn check_shared(
    request: &RenameRequest,
    scene: &Path,
    index: &Index,
    report: &ReferenceReport,
) -> Result<(), ReferenceError> {
    let others: Vec<PathBuf> = defining_scenes(index, &request.from)
        .into_iter()
        .filter(|other| other != scene)
        .collect();
    for reference in &report.references {
        let Some(other) = others
            .iter()
            .find(|other| reference.scenes.is_empty() || reference.scenes.contains(other))
        else {
            continue;
        };
        let scope = if reference.scenes.is_empty() {
            "for every scene".to_owned()
        } else {
            "for every scene the route reaches".to_owned()
        };
        return Err(invalid(format!(
            "{} {} names {:?} {scope}, and {} also defines it, so renaming it here would change that scene too. Rename it there as well or split the entry first",
            reference.file.display(),
            reference.pointer,
            request.from,
            other.display()
        )));
    }
    Ok(())
}

/// Refuse to write while game code spells the old ID, unless allowed.
fn check_code(request: &RenameRequest, code: &[CodeReference]) -> Result<(), ReferenceError> {
    if code.is_empty() || request.dry_run || request.allow_code_references {
        return Ok(());
    }
    let lines: Vec<String> = code
        .iter()
        .map(|found| format!("{}:{}: {}", found.file.display(), found.line, found.text))
        .collect();
    Err(invalid(format!(
        "game code names {:?}, and a rename cannot change code, so nothing was renamed:\n{}\nGame code is a Steelgum gap (AGENTS.md, \"Games drive the engine\"): port this code to authored data or a Steelgum capability, then rename. To rename anyway and fix the code by hand, pass allow_code_references (--allow-code-references on the command line)",
        request.from,
        lines.join("\n")
    )))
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
    let ops = references
        .iter()
        .map(|reference| {
            if !reference.key {
                return Ok(PatchOp::Replace {
                    path: reference.pointer.clone(),
                    value: serde_json::Value::String(to.to_owned()),
                });
            }
            let (parent, _) = reference.pointer.rsplit_once('/').ok_or_else(|| {
                fail(format!("key pointer {:?} has no parent", reference.pointer))
            })?;
            Ok(PatchOp::Move {
                from: reference.pointer.clone(),
                path: format!("{parent}/{}", token(to)),
            })
        })
        .collect::<Result<Vec<_>, ReferenceError>>()?;
    json_patch::apply(&mut node, &ops).map_err(|error| fail(error.to_string()))?;
    rewrite(before, &node, Numbers::Exact).map_err(|error| fail(error.to_string()))
}

/// Every renamed file must still load, and nothing the search covers may
/// name the old ID.
fn check_result(query: &Query, renamed: &ProjectFiles) -> Result<(), ReferenceError> {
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
        .find(|reference| reference.id == query.id && query.keeps(reference))
    {
        return Err(invalid(format!(
            "{} {} would still name {:?}",
            left.file.display(),
            left.pointer,
            query.id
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

//! Rename an object, group or material: a label edit in one field of one
//! file. A record keeps its UUID, and every reference to it, in its own
//! scene, other scenes, `steelgum.json`, materials and playtest routes,
//! stores that UUID, so nothing but the record's own `id` changes.
//!
//! The record is found by its label or UUID through [`Index`], the search
//! `find_references` runs. Game code that spells the old label as a string
//! literal and exact matches in untyped game data are reported, as
//! `find_references` lists them, and never changed.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    CodeReference, IdKind, Index, Reference, ReferenceError, Scenes, Search, Searched, path_list,
    scan,
};
use crate::file_edit::{self, ReplaceError, Replacement};
use crate::identity::{Lookup, Uuid};
use crate::json_patch::{self, PatchOp};
use crate::json_text::{Node, Numbers, rewrite};
use crate::playtest::fingerprint;
use steelgum_platform::error_chain::ErrorChain;

/// A rename of one record.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameRequest {
    /// `object` (an object or group) or `material`.
    pub kind: IdKind,
    /// The scene whose object or group labelled `from` to rename, when
    /// several scenes define that label. A UUID or a material takes none.
    #[serde(default)]
    pub scene: Option<PathBuf>,
    /// The record's label, or its UUID.
    pub from: String,
    pub to: String,
    /// The `sha256_before` a dry run reported. When given, the file must
    /// still have it.
    #[serde(default)]
    pub expected_sha256: Option<String>,
    /// Plan and check the rename without writing.
    #[serde(default)]
    pub dry_run: bool,
    /// Write the rename even though game code spells `from` as a string
    /// literal. The code is left unchanged.
    #[serde(default)]
    pub allow_code_references: bool,
    /// List every code file searched, not only their count and the matches.
    #[serde(default)]
    pub verbose: bool,
}

/// The one value a rename rewrites: the record's label.
#[derive(Clone, Debug, Serialize)]
pub struct Change {
    /// The record's definition, at its label's pointer.
    #[serde(flatten)]
    pub reference: Reference,
    /// The label before and after.
    pub old: String,
    pub new: String,
}

/// The file a rename changes.
#[derive(Clone, Debug, Serialize)]
pub struct FileChange {
    pub file: PathBuf,
    pub sha256_before: String,
    pub sha256_after: String,
    pub change: Change,
    #[serde(skip)]
    pub before: String,
    #[serde(skip)]
    pub after: String,
}

/// The planned or written rename.
#[derive(Clone, Debug, Serialize)]
pub struct RenamePlan {
    pub kind: IdKind,
    /// The UUID the record keeps.
    pub uuid: Uuid,
    /// The scene whose object or group is renamed. `None` for a material.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    pub from: String,
    pub to: String,
    pub written: bool,
    pub file: FileChange,
    /// References to the record. Each stores its UUID, so none changes.
    pub references: Vec<Reference>,
    /// Untyped matches in game data, left unchanged for the caller to review.
    pub untyped: Vec<Reference>,
    /// Game code lines that spell `from` as a string literal, left unchanged.
    pub code: Vec<CodeReference>,
    pub searched: Searched,
}

/// Plan a rename, check the result, and write it unless `dry_run`.
pub fn rename_id(root: &Path, request: &RenameRequest) -> Result<RenamePlan, ReferenceError> {
    check_request(request)?;
    let index = Index::load(root)?;
    let (search, definition) = find_record(request, &index)?;
    let uuid = definition.uuid.ok_or_else(|| {
        invalid(format!(
            "{} {} has no UUID yet. Run steelgum --upgrade-project first",
            definition.file.display(),
            definition.pointer
        ))
    })?;
    let report = index.report(&search, request.verbose);
    if !report.problems.is_empty() {
        let problems: Vec<String> = (report.problems.iter())
            .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
            .collect();
        return Err(ReferenceError::Unreadable(problems.join("\n")));
    }
    check_taken(request, &definition, &index)?;
    check_code(request, &report.code)?;

    let file = definition.file.clone();
    let before = index.files.text(&file).ok_or_else(|| {
        invalid(format!(
            "{} defines the record but was not loaded",
            file.display()
        ))
    })?;
    let after = relabel(&file, before, &definition.pointer, &request.to)?;
    let mut renamed = index.files.clone();
    renamed.set_text(&file, after.clone());
    check_result(&renamed)?;
    let change = FileChange {
        sha256_before: fingerprint(before.as_bytes()),
        sha256_after: fingerprint(after.as_bytes()),
        file,
        change: Change {
            reference: definition.clone(),
            old: search.id.clone(),
            new: request.to.clone(),
        },
        before: before.to_owned(),
        after,
    };
    if let Some(expected) = &request.expected_sha256
        && *expected != change.sha256_before
    {
        return Err(ReferenceError::Stale(change.file.clone()));
    }
    if !request.dry_run {
        write(root, &change)?;
    }
    Ok(RenamePlan {
        kind: request.kind,
        uuid,
        scene: (request.kind == IdKind::Object).then(|| change.file.clone()),
        from: search.id.clone(),
        to: request.to.clone(),
        written: !request.dry_run,
        file: change,
        references: report.references,
        untyped: report.untyped,
        code: report.code,
        searched: report.searched,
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

/// The search for the one record the request names, and its definition.
/// A label several scenes define needs the scene or the UUID.
fn find_record(
    request: &RenameRequest,
    index: &Index,
) -> Result<(Search, Reference), ReferenceError> {
    let scenes = match &request.scene {
        Some(scene) if !index.files.scenes.contains_key(scene) => {
            return Err(invalid(format!("{} is not a scene", scene.display())));
        }
        Some(scene) => Scenes::Only([scene.clone()].into()),
        None => Scenes::Every,
    };
    let lookup =
        Lookup::parse(&request.from).map_err(|error| invalid(ErrorChain(&error).to_string()))?;
    let search = match lookup {
        Lookup::Uuid(uuid) => index.search_uuid(uuid, Some(request.kind), &scenes)?,
        Lookup::Label(label) => Search::label(&label, Some(request.kind), scenes),
    };
    let (definitions, _) = index.typed(&search);
    match definitions.as_slice() {
        [definition] => Ok((search, definition.clone())),
        [] => Err(invalid(match &request.scene {
            Some(scene) => format!("{} defines no {:?}", scene.display(), search.id),
            None => format!("the project defines no {:?} {:?}", request.kind, search.id),
        })),
        several => {
            let files: Vec<PathBuf> = several.iter().map(|found| found.file.clone()).collect();
            Err(invalid(format!(
                "{:?} is defined in several scenes: {}. Pass the scene to rename it in, or the record's UUID",
                search.id,
                path_list(&files)
            )))
        }
    }
}

/// Refuse a new label another record of the kind already has where labels
/// must be unique: the record's scene, or the project for a material.
fn check_taken(
    request: &RenameRequest,
    definition: &Reference,
    index: &Index,
) -> Result<(), ReferenceError> {
    let scenes = match request.kind {
        IdKind::Object => Scenes::Only([definition.file.clone()].into()),
        _ => Scenes::Every,
    };
    let taken = Search::label(&request.to, Some(request.kind), scenes);
    if let Some(taken) = index.typed(&taken).0.first() {
        return Err(invalid(format!(
            "{:?} is already a {} in {}",
            request.to,
            taken.label,
            taken.file.display()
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

/// Replace the label at `pointer` in one file, keeping the rest of its text.
fn relabel(file: &Path, before: &str, pointer: &str, to: &str) -> Result<String, ReferenceError> {
    let fail = |message: String| invalid(format!("{}: {message}", file.display()));
    let mut node = Node::parse(before).map_err(|error| fail(ErrorChain(&error).to_string()))?;
    let operation = PatchOp::Replace {
        path: pointer.to_owned(),
        value: serde_json::Value::String(to.to_owned()),
    };
    json_patch::apply(&mut node, &[operation])
        .map_err(|error| fail(ErrorChain(&error).to_string()))?;
    rewrite(before, &node, Numbers::Exact).map_err(|error| fail(ErrorChain(&error).to_string()))
}

/// Every file must still load after the rename.
fn check_result(renamed: &super::files::SearchedFiles) -> Result<(), ReferenceError> {
    let (_, problems) = scan::scan(renamed);
    if problems.is_empty() {
        return Ok(());
    }
    let list: Vec<_> = problems
        .iter()
        .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
        .collect();
    Err(invalid(format!(
        "the rename would leave invalid files, so nothing was written:\n{}",
        list.join("\n")
    )))
}

/// Write the file if it still holds the text the rename read.
fn write(root: &Path, change: &FileChange) -> Result<(), ReferenceError> {
    let replacement = Replacement {
        path: &change.file,
        expected: change.before.as_bytes(),
        changed: change.after.as_bytes(),
    };
    file_edit::replace_many(root, &[replacement]).map_err(|error| match error {
        ReplaceError::Project(error) => ReferenceError::Project(error),
        ReplaceError::Stale(path) => ReferenceError::Stale(path),
        ReplaceError::Write { path, source } => ReferenceError::Write { path, source },
        error @ (ReplaceError::Read { .. }
        | ReplaceError::Exists(_)
        | ReplaceError::NotRemoved(_)
        | ReplaceError::Unrestored { .. }) => invalid(ErrorChain(&error).to_string()),
    })
}

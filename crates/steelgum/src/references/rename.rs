//! Rename an object, group or material: a label edit. A record keeps its
//! UUID, and every reference that stores the UUID keeps naming it, so a
//! material rename, the scene-internal references of an object and every
//! playtest route reference change nothing but the record's own `id`.
//!
//! References that still name objects by label are rewritten in the same
//! validated edit: the manifest's gameplay bindings, editor-only objects,
//! enclosure grid, camera anchors and preview model objects (F6's open
//! item in `docs/data-formats.md`). Once those store UUIDs, a rename writes
//! one field in one file, and the rewrite of other files, [`RenameScenes`]
//! and `check_shared` go. Until then an object may be renamed in several
//! scenes at once, so the entries they share, such as
//! `editor_only_objects`, change together. The references come from
//! [`Index::report`], the search `find_references` runs, so the two always
//! agree.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};

use super::files::SearchedFiles;
use super::{
    CodeReference, IdKind, Index, Reference, ReferenceError, ReferenceReport, Scenes, Search,
    Searched, path_list, scan,
};
use crate::file_edit::{self, ReplaceError, Replacement};
use crate::identity::{Lookup, Uuid};
use crate::json_patch::{self, PatchOp};
use crate::json_text::{Node, Numbers, rewrite};
use crate::playtest::fingerprint;
use steelgum_platform::error_chain::ErrorChain;

/// A rename of one ID.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameRequest {
    /// `object` (an object or group) or `material`.
    pub kind: IdKind,
    /// The scenes whose object or group to rename. Materials take none.
    #[serde(default)]
    pub scenes: RenameScenes,
    /// The record's label, or its UUID. A UUID names one record, so it
    /// takes no scenes beyond its own.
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
    /// List every code file searched, not only their count and the matches.
    #[serde(default)]
    pub verbose: bool,
}

/// The scenes an object or group rename covers. In JSON, omitted, a list of
/// scene paths, or `"all"`.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum RenameScenes {
    /// The one scene that defines the ID.
    #[default]
    Inferred,
    /// These scenes, each of which must define the ID.
    Listed(BTreeSet<PathBuf>),
    /// Every scene that defines the ID.
    All,
}

impl<'de> Deserialize<'de> for RenameScenes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ScenesVisitor;

        impl<'de> Visitor<'de> for ScenesVisitor {
            type Value = RenameScenes;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a list of scene paths, or \"all\"")
            }

            fn visit_str<E: de::Error>(self, text: &str) -> Result<RenameScenes, E> {
                match text {
                    "all" => Ok(RenameScenes::All),
                    other => Err(E::invalid_value(de::Unexpected::Str(other), &self)),
                }
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<RenameScenes, A::Error> {
                let mut scenes = BTreeSet::new();
                while let Some(scene) = items.next_element::<PathBuf>()? {
                    if !scenes.insert(scene.clone()) {
                        return Err(de::Error::custom(format!(
                            "scene {} is listed twice",
                            scene.display()
                        )));
                    }
                }
                if scenes.is_empty() {
                    return Err(de::Error::invalid_length(0, &self));
                }
                Ok(RenameScenes::Listed(scenes))
            }
        }

        deserializer.deserialize_any(ScenesVisitor)
    }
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

/// One record a rename relabels: its UUID stays.
#[derive(Clone, Debug, Serialize)]
pub struct RenamedRecord {
    pub file: PathBuf,
    /// `None` only for a record whose file stores no UUID yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<Uuid>,
}

/// The planned or written rename.
#[derive(Clone, Debug, Serialize)]
pub struct RenamePlan {
    pub kind: IdKind,
    /// Each record relabelled, with the UUID it keeps.
    pub records: Vec<RenamedRecord>,
    /// The scenes whose object or group is renamed, as given or inferred.
    /// Empty for a material.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<PathBuf>,
    pub from: String,
    pub to: String,
    pub written: bool,
    pub files: Vec<FileChange>,
    /// Untyped matches in game data, left unchanged for the caller to review.
    pub untyped: Vec<Reference>,
    /// Game code lines that spell `from` as a string literal, left unchanged.
    pub code: Vec<CodeReference>,
    pub searched: Searched,
}

/// Plan a rename, check the whole result, and write it unless `dry_run`.
pub fn rename_id(root: &Path, request: &RenameRequest) -> Result<RenamePlan, ReferenceError> {
    let index = Index::load(root)?;
    let by_label = by_label(request, &index)?;
    let request = &by_label;
    check_request(request)?;
    let scenes = rename_scenes(request, &index)?;
    let search = Search::label(
        &request.from,
        Some(request.kind),
        match request.kind {
            IdKind::Object => Scenes::Only(scenes.clone()),
            _ => Scenes::Every,
        },
    );
    let report = index.report(&search, request.verbose);
    if !report.problems.is_empty() {
        let problems: Vec<String> = (report.problems.iter())
            .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
            .collect();
        return Err(ReferenceError::Unreadable(problems.join("\n")));
    }
    if report.definitions.is_empty() {
        let place = match request.kind {
            IdKind::Object => path_list(&scenes),
            _ => crate::materials::MATERIALS_FILE.to_owned(),
        };
        return Err(invalid(format!("{place} defines no {:?}", request.from)));
    }
    let taken = Search::label(&request.to, search.kind, search.scenes.clone());
    if let Some(taken) = index.typed(&taken).0.first() {
        return Err(invalid(format!(
            "{:?} is already a {} in {}",
            request.to,
            taken.label,
            taken.file.display()
        )));
    }
    if request.kind == IdKind::Object {
        check_shared(request, &scenes, &index, &report)?;
    }
    check_code(request, &report.code)?;

    let mut by_file: BTreeMap<PathBuf, Vec<Reference>> = BTreeMap::new();
    // A reference that stores the record's UUID names it whatever its
    // label, so only the label and references by label change.
    let by_label = (report.references.iter()).filter(|reference| reference.uuid.is_none());
    for reference in report.definitions.iter().chain(by_label) {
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
    check_result(&search, &renamed)?;
    check_expected(request, &changes)?;
    if !request.dry_run {
        write(root, &changes)?;
    }
    Ok(RenamePlan {
        kind: request.kind,
        records: (report.definitions.iter())
            .map(|definition| RenamedRecord {
                file: definition.file.clone(),
                uuid: definition.uuid,
            })
            .collect(),
        scenes: scenes.into_iter().collect(),
        from: request.from.clone(),
        to: request.to.clone(),
        written: !request.dry_run,
        files: changes,
        untyped: report.untyped,
        code: report.code,
        searched: report.searched,
    })
}

fn invalid(message: String) -> ReferenceError {
    ReferenceError::Invalid(message)
}

/// The request with `from` as a label: a UUID becomes the label of the one
/// record it names, in that record's scene.
fn by_label(request: &RenameRequest, index: &Index) -> Result<RenameRequest, ReferenceError> {
    let lookup =
        Lookup::parse(&request.from).map_err(|error| invalid(ErrorChain(&error).to_string()))?;
    let Lookup::Uuid(uuid) = lookup else {
        return Ok(request.clone());
    };
    let wanted = match &request.scenes {
        RenameScenes::Listed(listed) => Scenes::Only(listed.clone()),
        RenameScenes::Inferred => Scenes::Every,
        RenameScenes::All => {
            return Err(invalid(format!(
                "{uuid} names one record, so it takes no scenes \"all\" (--all-scenes): rename it by label to cover every scene that defines the label"
            )));
        }
    };
    let search = index.search_uuid(uuid, Some(request.kind), &wanted)?;
    let scenes = match search.scenes {
        Scenes::Only(scenes) => RenameScenes::Listed(scenes),
        Scenes::Every => RenameScenes::Inferred,
    };
    Ok(RenameRequest {
        from: search.id,
        scenes,
        ..request.clone()
    })
}

fn check_request(request: &RenameRequest) -> Result<(), ReferenceError> {
    match (request.kind, &request.scenes) {
        (IdKind::Object, _) | (IdKind::Material, RenameScenes::Inferred) => {}
        (IdKind::Material, _) => {
            return Err(invalid(
                "materials are shared by every scene, so a material rename takes no scenes".into(),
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

/// The scenes whose object or group to rename: those listed, every scene
/// that defines `from`, or the only one that does. Empty for a material.
fn rename_scenes(
    request: &RenameRequest,
    index: &Index,
) -> Result<BTreeSet<PathBuf>, ReferenceError> {
    if request.kind != IdKind::Object {
        return Ok(BTreeSet::new());
    }
    let defining = index.defining_scenes(&request.from);
    match &request.scenes {
        RenameScenes::Listed(listed) => {
            for scene in listed {
                if !index.files.scenes.contains_key(scene) {
                    return Err(invalid(format!("{} is not a scene", scene.display())));
                }
                if !defining.contains(scene) {
                    return Err(invalid(format!(
                        "{} defines no {:?}",
                        scene.display(),
                        request.from
                    )));
                }
            }
            Ok(listed.clone())
        }
        RenameScenes::Inferred if defining.len() > 1 => Err(invalid(format!(
            "{:?} is defined in several scenes: {}. Pass the scenes to rename it in, or scenes \"all\" (--all-scenes on the command line) for every one",
            request.from,
            path_list(&defining)
        ))),
        RenameScenes::Inferred | RenameScenes::All if defining.is_empty() => Err(invalid(format!(
            "no scene defines an object or group {:?}",
            request.from
        ))),
        RenameScenes::Inferred | RenameScenes::All => Ok(defining),
    }
}

/// Refuse to rename a reference by label that also names the same ID in a
/// scene the rename leaves out, such as an editor-only object, an entry for
/// every scene. A reference that stores a UUID names one record, so it is
/// never shared. The refusal names every scene that defines the ID.
fn check_shared(
    request: &RenameRequest,
    scenes: &BTreeSet<PathBuf>,
    index: &Index,
    report: &ReferenceReport,
) -> Result<(), ReferenceError> {
    let defining = index.defining_scenes(&request.from);
    let left_out: BTreeSet<&PathBuf> = defining.difference(scenes).collect();
    let by_label = (report.references.iter()).filter(|reference| reference.uuid.is_none());
    for reference in by_label {
        let shared: Vec<&PathBuf> = (left_out.iter().copied())
            .filter(|other| reference.scenes.is_empty() || reference.scenes.contains(other))
            .collect();
        if shared.is_empty() {
            continue;
        }
        let scope = if reference.scenes.is_empty() {
            "for every scene"
        } else {
            "for each scene it applies to"
        };
        return Err(invalid(format!(
            "{} {} names {:?} {scope}, and {:?} is defined in {}. Renaming it only in {} would change that entry for {} too. Rename it in every scene that defines it (scenes \"all\", or --all-scenes on the command line), or split the entry first",
            reference.file.display(),
            reference.pointer,
            request.from,
            request.from,
            path_list(&defining),
            path_list(scenes),
            path_list(shared)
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

/// Rewrite the label and every reference by label in one file, keeping
/// the rest of its text. Every map key that names a record stores its UUID,
/// so a rename never rewrites a key.
fn rewrite_file(
    file: &Path,
    before: &str,
    references: &[Reference],
    to: &str,
) -> Result<String, ReferenceError> {
    let fail = |message: String| invalid(format!("{}: {message}", file.display()));
    let mut node = Node::parse(before).map_err(|error| fail(ErrorChain(&error).to_string()))?;
    let ops = references
        .iter()
        .map(|reference| match reference.key {
            false => Ok(PatchOp::Replace {
                path: reference.pointer.clone(),
                value: serde_json::Value::String(to.to_owned()),
            }),
            true => Err(fail(format!(
                "{} is a map key that names {:?} by label, which no format stores",
                reference.pointer, reference.id
            ))),
        })
        .collect::<Result<Vec<_>, ReferenceError>>()?;
    json_patch::apply(&mut node, &ops).map_err(|error| fail(ErrorChain(&error).to_string()))?;
    rewrite(before, &node, Numbers::Exact).map_err(|error| fail(ErrorChain(&error).to_string()))
}

/// Every renamed file must still load, and nothing the search covers may
/// name the old ID.
fn check_result(search: &Search, renamed: &SearchedFiles) -> Result<(), ReferenceError> {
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
        .find(|reference| reference.id == search.id && search.keeps(reference))
    {
        return Err(invalid(format!(
            "{} {} would still name {:?}",
            left.file.display(),
            left.pointer,
            search.id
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

/// Write every file, or none, through [`file_edit::replace_many`].
fn write(root: &Path, changes: &[FileChange]) -> Result<(), ReferenceError> {
    let replacements: Vec<Replacement<'_>> = changes
        .iter()
        .map(|change| Replacement {
            path: &change.file,
            expected: change.before.as_bytes(),
            changed: change.after.as_bytes(),
        })
        .collect();
    file_edit::replace_many(root, &replacements).map_err(|error| match error {
        ReplaceError::Project(error) => ReferenceError::Project(error),
        ReplaceError::Stale(path) => ReferenceError::Stale(path),
        ReplaceError::Write { path, source } => ReferenceError::Write { path, source },
        error @ (ReplaceError::Read { .. }
        | ReplaceError::Exists(_)
        | ReplaceError::NotRemoved(_)
        | ReplaceError::Unrestored { .. }) => invalid(ErrorChain(&error).to_string()),
    })
}

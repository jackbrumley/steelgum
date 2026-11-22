//! Validated edits of a project's JSON documents other than scenes.
//!
//! A document is `steelgum.json`, a playtest route in `playtests/`, or a data
//! file the game registers in `data_documents`, such as a weapon catalogue.
//! An edit is a JSON Patch against the revision the caller read. Steelgum
//! applies it in memory, checks the whole result, and only then replaces the
//! file. Unchanged parts keep their exact text, so the Git diff shows only
//! the edit.
//!
//! Checks run in this order: the engine's own rules for the manifest and
//! playtests, the game's JSON Schema, then the game's check command run
//! against the candidate file before anything is written.

use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::json_patch::{self, PatchOp};
use crate::json_text::{Node, Numbers, rewrite};
use crate::project::{MANIFEST_FILE, ProjectManifest};

/// The placeholder a check command uses for the candidate file's path.
pub const FILE_PLACEHOLDER: &str = "{file}";
const OUTPUT_LIMIT: usize = 4000;
const MAX_DOCUMENT_BYTES: u64 = 8 * 1024 * 1024;

/// A game data file or folder of files that tools may edit, declared in
/// `steelgum.json` under `data_documents`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DataDocument {
    pub id: String,
    pub label: String,
    /// One JSON file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// A folder whose `.json` files are each a document of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// A JSON Schema file the game ships, checked before every write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<PathBuf>,
    /// A command run from the project folder before every write, with
    /// `{file}` replaced by the candidate file's path. A non-zero exit
    /// rejects the edit and returns its output.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check: Vec<String>,
}

#[derive(Debug, Error)]
pub enum DocumentError {
    #[error(
        "unknown document {0:?}. Use steelgum.json, a playtests/NAME.json route, a registered data document ID, or a file in a registered folder"
    )]
    Unknown(String),
    #[error("{path} changed since it was read. Read it again and retry with its sha256")]
    Stale { path: PathBuf },
    #[error("{path} already exists. Pass its sha256 to edit it")]
    Exists { path: PathBuf },
    #[error("{path} does not exist. Omit expected_sha256 to create it")]
    Missing { path: PathBuf },
    #[error("could not access {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is not valid JSON: {source}")]
    Json {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error(transparent)]
    Patch(#[from] json_patch::PatchError),
    #[error("{0}")]
    Invalid(String),
    #[error("{path} does not match its schema:\n{problems}")]
    Schema { path: PathBuf, problems: String },
    #[error("the game's check rejected {path}:\n{output}")]
    Check { path: PathBuf, output: String },
    #[error(transparent)]
    Project(#[from] crate::project::ProjectError),
}

/// What kind of document a name refers to, and its rules.
#[derive(Clone, Debug, PartialEq)]
pub enum DocumentKind {
    Manifest,
    Playtest,
    Data(DataDocument),
}

/// A resolved document: its project-relative path and kind.
#[derive(Clone, Debug)]
pub struct Document {
    pub name: String,
    pub path: PathBuf,
    pub kind: DocumentKind,
    /// A game-registered folder kind that also applies, such as a schema for playtests.
    pub extra: Option<DataDocument>,
}

/// A document's current text and fingerprint.
#[derive(Debug, Serialize)]
pub struct DocumentRead {
    pub document: String,
    pub path: PathBuf,
    pub sha256: String,
    #[serde(skip)]
    pub node: Node,
}

/// The exact text on both sides of an edit.
#[derive(Debug, Serialize)]
pub struct DocumentReceipt {
    pub document: String,
    pub path: PathBuf,
    pub created: bool,
    pub sha256: String,
    /// JSON Pointers the patch wrote.
    pub changed: Vec<String>,
    /// Output of the game's check command, when one ran.
    pub check_output: Option<String>,
    #[serde(skip)]
    pub before: String,
    #[serde(skip)]
    pub after: String,
}

/// Check the `data_documents` declarations in the manifest.
pub fn validate_declarations(documents: &[DataDocument]) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    for document in documents {
        let id = &document.id;
        if !crate::valid_id(id) || !ids.insert(id) || document.label.trim().is_empty() {
            return Err(format!(
                "data document {id:?} needs a unique stable ID and a label"
            ));
        }
        let paths = [&document.path, &document.folder, &document.schema];
        for path in paths.into_iter().flatten() {
            if !relative(path) {
                return Err(format!(
                    "data document {id:?} paths must stay inside the project"
                ));
            }
        }
        if document.path.is_some() == document.folder.is_some() {
            return Err(format!(
                "data document {id:?} needs exactly one of path or folder"
            ));
        }
        if document.path.as_deref() == Some(Path::new(MANIFEST_FILE)) {
            return Err(format!(
                "data document {id:?} cannot register steelgum.json"
            ));
        }
        if !document.check.is_empty()
            && !document
                .check
                .iter()
                .any(|arg| arg.contains(FILE_PLACEHOLDER))
        {
            return Err(format!(
                "data document {id:?} check must pass the candidate file as {FILE_PLACEHOLDER}"
            ));
        }
    }
    Ok(())
}

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

fn fingerprint(text: &str) -> String {
    crate::playtest::fingerprint(text.as_bytes())
}

/// Every document the project can edit, with whether each file exists.
pub fn list(root: &Path) -> Result<Vec<(String, PathBuf, String)>, DocumentError> {
    let manifest = manifest(root)?;
    let mut documents = vec![(
        MANIFEST_FILE.to_owned(),
        PathBuf::from(MANIFEST_FILE),
        "manifest".to_owned(),
    )];
    let mut folders: Vec<(PathBuf, String)> = vec![(
        PathBuf::from(crate::playtest::ROUTE_DIRECTORY),
        "playtest".into(),
    )];
    for document in &manifest.data_documents {
        match (&document.path, &document.folder) {
            (Some(path), _) => {
                documents.push((document.id.clone(), path.clone(), document.label.clone()))
            }
            (_, Some(folder)) => folders.push((folder.clone(), document.label.clone())),
            _ => {}
        }
    }
    folders.dedup_by(|a, b| a.0 == b.0);
    for (folder, label) in folders {
        for path in json_files(root, &folder)? {
            documents.push((path.to_string_lossy().into_owned(), path, label.clone()));
        }
    }
    Ok(documents)
}

fn json_files(root: &Path, folder: &Path) -> Result<Vec<PathBuf>, DocumentError> {
    let entries = match std::fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(DocumentError::Io {
                path: folder.to_owned(),
                source,
            });
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| DocumentError::Io {
            path: folder.to_owned(),
            source,
        })?;
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && entry.path().extension().is_some_and(|ext| ext == "json") {
            files.push(folder.join(entry.file_name()));
        }
    }
    files.sort();
    Ok(files)
}

fn manifest(root: &Path) -> Result<ProjectManifest, DocumentError> {
    ProjectManifest::discover(root)?
        .ok_or_else(|| DocumentError::Invalid("the project's steelgum.json is missing".into()))
}

/// Resolve a document name: `steelgum.json`, a data document ID, or a
/// project-relative JSON file inside `playtests/` or a registered folder.
pub fn resolve(root: &Path, name: &str) -> Result<Document, DocumentError> {
    let unknown = || DocumentError::Unknown(name.to_owned());
    if name == MANIFEST_FILE {
        return Ok(Document {
            name: name.into(),
            path: MANIFEST_FILE.into(),
            kind: DocumentKind::Manifest,
            extra: None,
        });
    }
    let manifest = manifest(root)?;
    if let Some(document) = manifest
        .data_documents
        .iter()
        .find(|document| document.id == name)
    {
        let path = document.path.clone().ok_or_else(|| {
            DocumentError::Invalid(format!(
                "{name:?} is a folder; name one of its files, such as FOLDER/NAME.json"
            ))
        })?;
        return Ok(Document {
            name: name.into(),
            path,
            kind: DocumentKind::Data(document.clone()),
            extra: None,
        });
    }
    let path = PathBuf::from(name);
    let file = path
        .file_name()
        .and_then(|file| file.to_str())
        .ok_or_else(unknown)?;
    let stem_ok = file.strip_suffix(".json").is_some_and(crate::valid_id);
    if !relative(&path) || !stem_ok {
        return Err(unknown());
    }
    let parent = path.parent().ok_or_else(unknown)?;
    let registered = manifest
        .data_documents
        .iter()
        .find(|document| document.folder.as_deref() == Some(parent))
        .cloned();
    if parent == Path::new(crate::playtest::ROUTE_DIRECTORY) {
        return Ok(Document {
            name: name.into(),
            path,
            kind: DocumentKind::Playtest,
            extra: registered,
        });
    }
    let registered = registered.ok_or_else(unknown)?;
    Ok(Document {
        name: name.into(),
        path,
        kind: DocumentKind::Data(registered),
        extra: None,
    })
}

/// Read a document's text and fingerprint.
pub fn read(root: &Path, name: &str) -> Result<DocumentRead, DocumentError> {
    let document = resolve(root, name)?;
    let text = read_text(root, &document.path)?.ok_or(DocumentError::Missing {
        path: document.path.clone(),
    })?;
    let node = Node::parse(&text).map_err(|source| DocumentError::Json {
        path: document.path.clone(),
        source,
    })?;
    Ok(DocumentRead {
        document: document.name,
        path: document.path,
        sha256: fingerprint(&text),
        node,
    })
}

fn read_text(root: &Path, path: &Path) -> Result<Option<String>, DocumentError> {
    let full = root.join(path);
    match std::fs::metadata(&full) {
        Ok(metadata) if metadata.len() > MAX_DOCUMENT_BYTES => {
            return Err(DocumentError::Invalid(format!(
                "{} is larger than 8 MiB",
                path.display()
            )));
        }
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(DocumentError::Io {
                path: path.to_owned(),
                source,
            });
        }
    }
    let resolved = crate::project::resolve_project_path(root, path)?;
    std::fs::read_to_string(resolved)
        .map(Some)
        .map_err(|source| DocumentError::Io {
            path: path.to_owned(),
            source,
        })
}

/// Apply a patch to the revision with `expected_sha256`, or create the file
/// from `initial` when `expected_sha256` is `None`, and write it if every
/// check passes.
pub fn edit(
    root: &Path,
    name: &str,
    expected_sha256: Option<&str>,
    initial: Option<&Value>,
    patch: &[PatchOp],
) -> Result<DocumentReceipt, DocumentError> {
    let document = resolve(root, name)?;
    let path = document.path.clone();
    let current = read_text(root, &path)?;
    let (before, mut node) = match (expected_sha256, &current) {
        (Some(_), None) => return Err(DocumentError::Missing { path }),
        (None, Some(_)) => return Err(DocumentError::Exists { path }),
        (Some(expected), Some(text)) => {
            if fingerprint(text) != expected {
                return Err(DocumentError::Stale { path });
            }
            let node = Node::parse(text).map_err(|source| DocumentError::Json {
                path: path.clone(),
                source,
            })?;
            (text.clone(), node)
        }
        (None, None) => {
            if document.kind == DocumentKind::Manifest {
                return Err(DocumentError::Invalid(
                    "steelgum.json cannot be created through a document edit".into(),
                ));
            }
            let start = initial.map_or(Node::Object(Vec::new()), Node::from_value);
            let mut text = String::new();
            text.push_str(&start.to_pretty());
            text.push('\n');
            (text, start)
        }
    };
    if initial.is_some() && expected_sha256.is_some() {
        return Err(DocumentError::Invalid(
            "initial content applies only when creating a document".into(),
        ));
    }
    json_patch::apply(&mut node, patch)?;
    let after = if current.is_some() {
        rewrite(&before, &node, Numbers::Exact).map_err(|source| DocumentError::Json {
            path: path.clone(),
            source,
        })?
    } else {
        format!("{}\n", node.to_pretty())
    };
    if current.as_deref() == Some(after.as_str()) {
        return Err(DocumentError::Invalid("the patch changes nothing".into()));
    }
    let value = node.to_value().map_err(|source| DocumentError::Json {
        path: path.clone(),
        source,
    })?;
    check_engine_rules(root, &document, &after)?;
    let rules = [document_rules(&document), document.extra.as_ref()];
    let mut check_output = None;
    for rules in rules.into_iter().flatten() {
        check_schema(root, rules, &path, &value)?;
        if let Some(output) = run_check(root, rules, &path, &after)? {
            check_output = Some(output);
        }
    }
    write(root, &path, current.as_deref(), &after)?;
    Ok(DocumentReceipt {
        document: document.name,
        sha256: fingerprint(&after),
        created: current.is_none(),
        changed: patch
            .iter()
            .filter(|op| !matches!(op, PatchOp::Test { .. }))
            .map(|op| op.target().to_owned())
            .collect(),
        path,
        check_output,
        before: current.unwrap_or_default(),
        after,
    })
}

fn document_rules(document: &Document) -> Option<&DataDocument> {
    match &document.kind {
        DocumentKind::Data(rules) => Some(rules),
        _ => None,
    }
}

fn check_engine_rules(root: &Path, document: &Document, text: &str) -> Result<(), DocumentError> {
    match document.kind {
        DocumentKind::Manifest => {
            ProjectManifest::parse(&root.join(MANIFEST_FILE), text.as_bytes())?;
            Ok(())
        }
        DocumentKind::Playtest => crate::playtest::validate_route(root, &document.path, text)
            .map_err(|error| {
                DocumentError::Invalid(format!("{}: {error}", document.path.display()))
            }),
        DocumentKind::Data(_) => Ok(()),
    }
}

fn check_schema(
    root: &Path,
    rules: &DataDocument,
    path: &Path,
    value: &Value,
) -> Result<(), DocumentError> {
    let Some(schema_path) = &rules.schema else {
        return Ok(());
    };
    let text = read_text(root, schema_path)?.ok_or_else(|| DocumentError::Missing {
        path: schema_path.clone(),
    })?;
    let schema: Value = serde_json::from_str(&text).map_err(|source| DocumentError::Json {
        path: schema_path.clone(),
        source,
    })?;
    crate::json_schema::check_schema(&schema)
        .map_err(|error| DocumentError::Invalid(format!("{}: {error}", schema_path.display())))?;
    crate::json_schema::validate(&schema, value).map_err(|problems| DocumentError::Schema {
        path: path.to_owned(),
        problems: problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

/// Run the game's check against a candidate copy beside the real file.
fn run_check(
    root: &Path,
    rules: &DataDocument,
    path: &Path,
    text: &str,
) -> Result<Option<String>, DocumentError> {
    let Some((program, arguments)) = rules.check.split_first() else {
        return Ok(None);
    };
    let io = |source| DocumentError::Io {
        path: path.to_owned(),
        source,
    };
    let folder = root.join(path.parent().unwrap_or(Path::new("")));
    std::fs::create_dir_all(&folder).map_err(io)?;
    let mut candidate = tempfile::Builder::new()
        .prefix(".steelgum-candidate-")
        .suffix(".json")
        .tempfile_in(&folder)
        .map_err(io)?;
    std::io::Write::write_all(&mut candidate, text.as_bytes()).map_err(io)?;
    let file = candidate.path().to_string_lossy().into_owned();
    let output = Command::new(program)
        .args(
            arguments
                .iter()
                .map(|argument| argument.replace(FILE_PLACEHOLDER, &file)),
        )
        .current_dir(root)
        .output()
        .map_err(|source| DocumentError::Io {
            path: PathBuf::from(program),
            source,
        })?;
    let mut report = String::from_utf8_lossy(&output.stdout).into_owned();
    report.push_str(&String::from_utf8_lossy(&output.stderr));
    let report = tail(&report.replace(&file, &path.to_string_lossy()));
    if !output.status.success() {
        return Err(DocumentError::Check {
            path: path.to_owned(),
            output: report,
        });
    }
    Ok(Some(report))
}

fn tail(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().rev().nth(OUTPUT_LIMIT) {
        Some((at, _)) => format!("…{}", &text[at..]),
        None => text.to_owned(),
    }
}

fn write(
    root: &Path,
    path: &Path,
    expected: Option<&str>,
    text: &str,
) -> Result<(), DocumentError> {
    let io = |source| DocumentError::Io {
        path: path.to_owned(),
        source,
    };
    match expected {
        Some(expected) => {
            let target = crate::project::resolve_project_path(root, path)?;
            let replaced = crate::file_edit::replace_unchanged(
                &root.join(path),
                &target,
                expected.as_bytes(),
                text.as_bytes(),
            )
            .map_err(io)?;
            if !replaced {
                return Err(DocumentError::Stale {
                    path: path.to_owned(),
                });
            }
            Ok(())
        }
        None => {
            let full = root.join(path);
            let folder = full
                .parent()
                .ok_or_else(|| DocumentError::Invalid("a document needs a folder".into()))?;
            std::fs::create_dir_all(folder).map_err(io)?;
            let resolved_root = root.canonicalize().map_err(io)?;
            if !folder
                .canonicalize()
                .map_err(io)?
                .starts_with(&resolved_root)
            {
                return Err(DocumentError::Invalid(format!(
                    "{} resolves outside the project",
                    path.display()
                )));
            }
            let mut file = tempfile::NamedTempFile::new_in(folder).map_err(io)?;
            std::io::Write::write_all(&mut file, text.as_bytes()).map_err(io)?;
            file.persist_noclobber(&full)
                .map_err(|error| match error.error.kind() {
                    std::io::ErrorKind::AlreadyExists => DocumentError::Exists {
                        path: path.to_owned(),
                    },
                    _ => io(error.error),
                })?;
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "documents_tests.rs"]
mod tests;

//! Validated edits of a project's JSON documents other than scenes.
//!
//! A document is `steelgum.json`, a playtest route in `playtests/`, a
//! document of a registered kind (see [`crate::kinds`]), such as
//! `materials.json`, or a data file the game registers in `data_documents`,
//! such as a weapon catalogue. An edit is a JSON Patch against the revision
//! the caller read. Steelgum applies it in memory, checks the whole result,
//! and only then replaces the file. Unchanged parts keep their exact text,
//! so the Git diff shows only the edit. [`plan`] runs every check and
//! returns the result without writing, for a dry run.
//!
//! Checks run in this order: the registered kind (its header, which must
//! name the current version, then its schema and rules), the engine's own rules for the
//! manifest and playtests, the game's JSON Schema, then the game's check
//! command run against the candidate file before anything is written.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::json_patch::{self, PatchOp};
use crate::json_text::{Node, Numbers, rewrite};
use crate::kinds::{self, KindError, KindRegistry, Location};
use crate::project::{MANIFEST_FILE, ProjectManifest};

mod changes;
mod check;
mod files;
mod identity;
mod rules;

pub use changes::ValueChange;
use check::run_check;
use files::{json_files, read_text, write};
pub use identity::{IdentityAction, IdentityChange};
pub use rules::validate_declarations;
use rules::{check_engine_rules, check_kind, check_schema, load_schema, relative};

/// The placeholder a check command uses for the candidate file's path.
pub const FILE_PLACEHOLDER: &str = "{file}";
const MAX_DOCUMENT_BYTES: u64 = 8 * 1024 * 1024;

/// A game data file or folder of files that tools may edit, declared in
/// `steelgum.json` under `data_documents`.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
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
    /// A registered document kind, such as an engine profile. The kind
    /// supplies the schema, migrations and rules, so `schema` stays unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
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
    #[error(transparent)]
    EngineKinds(#[from] kinds::EngineKindsError),
    #[error(
        "unknown document {0:?}. Use steelgum.json, a playtests/NAME.json route, a registered data document ID, a registered kind's file, or a file in a registered folder"
    )]
    Unknown(String),
    #[error("{path} changed since it was read. Read it again and retry with its sha256")]
    Stale { path: PathBuf },
    #[error("{path} already exists. Pass its sha256 to edit it")]
    Exists { path: PathBuf },
    #[error("{path} does not exist. Omit expected_sha256 to create it")]
    Missing { path: PathBuf },
    #[error("could not access {path}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{path} is not valid JSON")]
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
    /// The kind's problems are the source, so an error chain such as
    /// `ErrorChain` prints them once.
    #[error("{path} failed its document kind's checks")]
    Kind {
        path: PathBuf,
        #[source]
        error: KindError,
    },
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
    /// A registered kind at its fixed path, such as `materials.json`.
    Registered(String),
    /// A file declared in `data_documents`, of a registered kind or with the game's schema.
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

impl Document {
    /// The registered kind this document must be, if any.
    pub fn kind_id(&self) -> Option<&str> {
        match &self.kind {
            DocumentKind::Registered(kind) => Some(kind),
            DocumentKind::Data(rules) => rules.kind.as_deref(),
            DocumentKind::Playtest => self.extra.as_ref().and_then(|rules| rules.kind.as_deref()),
            DocumentKind::Manifest => None,
        }
    }
}

/// One entry in the list of editable documents.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Listing {
    /// The name to pass to [`read`] and [`edit`].
    pub document: String,
    pub path: PathBuf,
    pub label: String,
    /// `manifest`, `playtest`, `data`, or a registered kind ID.
    pub kind: String,
    pub exists: bool,
}

/// A document's current text and fingerprint.
#[derive(Debug, Serialize)]
pub struct DocumentRead {
    pub document: String,
    pub path: PathBuf,
    pub sha256: String,
    /// The registered kind, whose schema `steelgum_documents` describes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip)]
    pub node: Node,
}

/// The exact text on both sides of an edit, planned or written.
#[derive(Debug, Serialize)]
pub struct DocumentReceipt {
    pub document: String,
    pub path: PathBuf,
    pub created: bool,
    pub sha256: String,
    /// JSON Pointers the patch wrote.
    pub changed: Vec<String>,
    /// Each written value before and after the patch.
    pub changes: Vec<ValueChange>,
    /// Each new record's minted UUID and each label resolved to a UUID.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub identity: Vec<IdentityChange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Output of the game's check command, when one ran.
    pub check_output: Option<String>,
    /// The text before the edit, or None when the edit creates the document.
    #[serde(skip)]
    pub before: Option<String>,
    #[serde(skip)]
    pub after: String,
}

fn fingerprint(text: &str) -> String {
    crate::playtest::fingerprint(text.as_bytes())
}

/// Every document the project can edit, with whether each file exists.
pub fn list(root: &Path) -> Result<Vec<Listing>, DocumentError> {
    let manifest = manifest(root)?;
    let entry = |document: String, path: PathBuf, label: &str, kind: &str| Listing {
        exists: root.join(&path).is_file(),
        document,
        path,
        label: label.to_owned(),
        kind: kind.to_owned(),
    };
    let mut documents = vec![entry(
        MANIFEST_FILE.to_owned(),
        PathBuf::from(MANIFEST_FILE),
        "Project manifest",
        "manifest",
    )];
    for kind in kinds::engine()?.iter() {
        // The manifest is a registered kind too, listed first above.
        if let Location::Fixed(path) = kind.location()
            && path != MANIFEST_FILE
        {
            documents.push(entry(path.into(), path.into(), kind.label(), kind.id()));
        }
    }
    let mut folders: Vec<(PathBuf, String, String)> = vec![(
        PathBuf::from(crate::playtest::ROUTE_DIRECTORY),
        "Playtest route".into(),
        "playtest".into(),
    )];
    for document in &manifest.data_documents {
        let kind = document.kind.as_deref().unwrap_or("data");
        match (&document.path, &document.folder) {
            (Some(path), _) => documents.push(entry(
                document.id.clone(),
                path.clone(),
                &document.label,
                kind,
            )),
            (_, Some(folder)) => {
                folders.push((folder.clone(), document.label.clone(), kind.to_owned()))
            }
            _ => {}
        }
    }
    folders.dedup_by(|a, b| a.0 == b.0);
    for (folder, label, kind) in folders {
        for path in json_files(root, &folder)? {
            documents.push(entry(
                path.to_string_lossy().into_owned(),
                path,
                &label,
                &kind,
            ));
        }
    }
    Ok(documents)
}

/// The project-relative paths of every document of a registered kind, with the kind ID.
pub fn registered(root: &Path) -> Result<Vec<(PathBuf, String)>, DocumentError> {
    let kinds = kinds::engine()?;
    Ok(list(root)?
        .into_iter()
        .filter(|listing| kinds.get(&listing.kind).is_some())
        .map(|listing| (listing.path, listing.kind))
        .collect())
}

fn manifest(root: &Path) -> Result<ProjectManifest, DocumentError> {
    ProjectManifest::discover(root)?
        .ok_or_else(|| DocumentError::Invalid("the project's steelgum.json is missing".into()))
}

/// Resolve a document name: `steelgum.json`, a registered kind's fixed
/// path, a data document ID, or a project-relative JSON file inside
/// `playtests/` or a registered folder.
pub fn resolve(root: &Path, name: &str) -> Result<Document, DocumentError> {
    resolve_in(kinds::engine()?, root, name)
}

fn resolve_in(kinds: &KindRegistry, root: &Path, name: &str) -> Result<Document, DocumentError> {
    let unknown = || DocumentError::Unknown(name.to_owned());
    let document = |path: PathBuf, kind| Document {
        name: name.into(),
        path,
        kind,
        extra: None,
    };
    if name == MANIFEST_FILE {
        return Ok(document(MANIFEST_FILE.into(), DocumentKind::Manifest));
    }
    if let Some(kind) = kinds.fixed(Path::new(name)) {
        return Ok(document(
            name.into(),
            DocumentKind::Registered(kind.id().to_owned()),
        ));
    }
    let manifest = manifest(root)?;
    if let Some(declared) = manifest
        .data_documents
        .iter()
        .find(|declared| declared.id == name)
    {
        let path = declared.path.clone().ok_or_else(|| {
            DocumentError::Invalid(format!(
                "{name:?} is a folder; name one of its files, such as FOLDER/NAME.json"
            ))
        })?;
        return Ok(document(path, DocumentKind::Data(declared.clone())));
    }
    let path = PathBuf::from(name);
    let file = path
        .file_name()
        .and_then(|file| file.to_str())
        .ok_or_else(unknown)?;
    let stem_ok = file
        .strip_suffix(".json")
        .is_some_and(crate::identity::valid_label);
    if !relative(&path) || !stem_ok {
        return Err(unknown());
    }
    let parent = path.parent().ok_or_else(unknown)?;
    let registered = manifest
        .data_documents
        .iter()
        .find(|declared| declared.folder.as_deref() == Some(parent))
        .cloned();
    if parent == Path::new(crate::playtest::ROUTE_DIRECTORY) {
        return Ok(Document {
            extra: registered,
            ..document(path, DocumentKind::Playtest)
        });
    }
    let registered = registered.ok_or_else(unknown)?;
    Ok(document(path, DocumentKind::Data(registered)))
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
        kind: document.kind_id().map(str::to_owned),
        document: document.name,
        path: document.path,
        sha256: fingerprint(&text),
        node,
    })
}

/// Check an existing document against its registered kind and the game's
/// schemas without running the game's check command. Returns `None` when
/// the file does not exist.
pub fn schema_problems(
    root: &Path,
    name: &str,
) -> Result<Option<Vec<crate::json_schema::Problem>>, DocumentError> {
    let document = resolve(root, name)?;
    let Some(text) = read_text(root, &document.path)? else {
        return Ok(None);
    };
    let value =
        crate::json_text::parse_value(text.as_bytes()).map_err(|source| DocumentError::Json {
            path: document.path.clone(),
            source,
        })?;
    let mut problems = Vec::new();
    let engine = kinds::engine()?;
    if let Some(kind) = document.kind_id().and_then(|id| engine.get(id))
        && let Err(error) = kind.load(
            value.clone(),
            &kinds::KindContext {
                root,
                document: &document.path,
                named_files: crate::kinds::NamedFiles::Check,
            },
        )
    {
        problems.extend(error.problems);
    }
    for rules in [document_rules(&document), document.extra.as_ref()]
        .into_iter()
        .flatten()
    {
        if let Some(schema) = load_schema(root, rules)?
            && let Err(found) = crate::json_schema::validate(&schema, &value)
        {
            problems.extend(found);
        }
    }
    Ok(Some(problems))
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
    let receipt = plan(root, name, expected_sha256, initial, patch)?;
    let expected = receipt.before.as_deref();
    write(root, &receipt.path, expected, &receipt.after)?;
    Ok(receipt)
}

/// Run every check of [`edit`] and return the result without writing.
pub fn plan(
    root: &Path,
    name: &str,
    expected_sha256: Option<&str>,
    initial: Option<&Value>,
    patch: &[PatchOp],
) -> Result<DocumentReceipt, DocumentError> {
    plan_in(
        kinds::engine()?,
        root,
        name,
        expected_sha256,
        initial,
        patch,
    )
}

fn plan_in(
    kinds: &KindRegistry,
    root: &Path,
    name: &str,
    expected_sha256: Option<&str>,
    initial: Option<&Value>,
    patch: &[PatchOp],
) -> Result<DocumentReceipt, DocumentError> {
    let document = resolve_in(kinds, root, name)?;
    let path = document.path.clone();
    let current = read_text(root, &path)?;
    if initial.is_some() && expected_sha256.is_some() {
        return Err(DocumentError::Invalid(
            "initial content applies only when creating a document".into(),
        ));
    }
    let (before, original) = starting_point(
        kinds,
        &document,
        expected_sha256,
        current.as_deref(),
        initial,
    )?;
    let mut node = original.clone();
    json_patch::apply(&mut node, patch)?;
    let json_error = |source| DocumentError::Json {
        path: path.clone(),
        source,
    };
    let identity = identity::settle(
        kinds,
        root,
        &document,
        current.is_some(),
        &original,
        &mut node,
    )?;
    let value = check_kind(kinds, root, &document, node.to_value().map_err(json_error)?)?;
    let after = if current.is_some() {
        rewrite(&before, &node, Numbers::Exact).map_err(json_error)?
    } else {
        format!("{}\n", node.to_pretty())
    };
    if current.as_deref() == Some(after.as_str()) {
        return Err(DocumentError::Invalid("the patch changes nothing".into()));
    }
    check_engine_rules(root, &document, &after)?;
    let rules = [document_rules(&document), document.extra.as_ref()];
    let mut check_output = None;
    for rules in rules.into_iter().flatten() {
        check_schema(root, rules, &path, &value)?;
        if let Some(output) = run_check(root, rules, &path, &after)? {
            check_output = Some(output);
        }
    }
    Ok(DocumentReceipt {
        kind: document.kind_id().map(str::to_owned),
        document: document.name,
        sha256: fingerprint(&after),
        created: current.is_none(),
        changed: patch
            .iter()
            .filter(|op| !matches!(op, PatchOp::Test { .. }))
            .map(|op| op.target().to_owned())
            .collect(),
        changes: changes::value_changes(&original, &node, patch),
        identity,
        path,
        check_output,
        before: current,
        after,
    })
}

/// The text and tree a patch applies to: the current revision, or a new
/// document's starting content.
fn starting_point(
    kinds: &KindRegistry,
    document: &Document,
    expected_sha256: Option<&str>,
    current: Option<&str>,
    initial: Option<&Value>,
) -> Result<(String, Node), DocumentError> {
    let path = &document.path;
    match (expected_sha256, current) {
        (Some(_), None) => Err(DocumentError::Missing { path: path.clone() }),
        (None, Some(_)) => Err(DocumentError::Exists { path: path.clone() }),
        (Some(expected), Some(text)) => {
            if fingerprint(text) != expected {
                return Err(DocumentError::Stale { path: path.clone() });
            }
            let node = Node::parse(text).map_err(|source| DocumentError::Json {
                path: path.clone(),
                source,
            })?;
            Ok((text.to_owned(), node))
        }
        (None, None) => {
            if document.kind == DocumentKind::Manifest {
                return Err(DocumentError::Invalid(
                    "steelgum.json cannot be created through a document edit".into(),
                ));
            }
            // A registered kind starts with its header at the current
            // version, so a patch only adds content.
            let version = document.kind_id().and_then(|id| kinds.get(id)).map(|kind| {
                let mut header = Vec::new();
                if kind.unheaded().is_headed(kind.version()) {
                    header.push((
                        kinds::header::KIND_FIELD.into(),
                        Node::String(kind.id().to_owned()),
                    ));
                }
                header.push((
                    kinds::header::VERSION_FIELD.into(),
                    Node::Number(kind.version().to_string()),
                ));
                Node::Object(header)
            });
            let start = match initial {
                Some(initial) => Node::from_value(initial),
                None => version.unwrap_or(Node::Object(Vec::new())),
            };
            Ok((format!("{}\n", start.to_pretty()), start))
        }
    }
}

pub(super) fn document_rules(document: &Document) -> Option<&DataDocument> {
    match &document.kind {
        DocumentKind::Data(rules) => Some(rules),
        _ => None,
    }
}

#[cfg(test)]
mod migration_tests;
#[cfg(test)]
#[path = "documents_tests.rs"]
mod tests;

//! Loading and checking existing documents through their registered kind,
//! without editing them.

use std::path::Path;

use serde_json::Value;

use super::files::read_text;
use super::{Document, DocumentError, kinds_for, resolve};
use crate::kinds::{self, KindRegistry};

/// Check an existing document against its registered kind without running
/// the game's check command. Returns `None` when the file does not exist.
pub fn schema_problems(
    root: &Path,
    name: &str,
) -> Result<Option<Vec<crate::json_schema::Problem>>, DocumentError> {
    let document = resolve(root, name)?;
    let Some(value) = read_value(root, &document)? else {
        return Ok(None);
    };
    let Some(id) = document.kind_id() else {
        return Ok(Some(Vec::new()));
    };
    let kinds = kinds_for(root, &document)?;
    let kind = registered_kind(&kinds, id)?;
    let context = kinds::KindContext {
        root,
        document: &document.path,
        named_files: crate::kinds::NamedFiles::Check,
    };
    Ok(Some(match kind.load(value, &context) {
        Ok(_) => Vec::new(),
        Err(error) => error.problems,
    }))
}

/// Load a document of a registered kind, such as a game's data document by
/// its `data_documents` ID: read it, refuse any version but the current
/// one, and check it against its kind's schema and rules. Games read their
/// data through this, so the file is checked as every tool checks it.
pub fn load(root: &Path, name: &str) -> Result<Value, DocumentError> {
    let document = resolve(root, name)?;
    let id = document.kind_id().ok_or_else(|| {
        DocumentError::Invalid(format!(
            "{name} is not a document of a registered kind; read it with read"
        ))
    })?;
    let kinds = kinds_for(root, &document)?;
    let kind = registered_kind(&kinds, id)?;
    let value = read_value(root, &document)?.ok_or_else(|| DocumentError::Missing {
        path: document.path.clone(),
    })?;
    let context = kinds::KindContext {
        root,
        document: &document.path,
        named_files: crate::kinds::NamedFiles::Check,
    };
    kind.load(value, &context)
        .map_err(|error| DocumentError::Kind {
            path: document.path.clone(),
            error,
        })
}

/// A document's parsed value, or `None` when the file does not exist.
fn read_value(root: &Path, document: &Document) -> Result<Option<Value>, DocumentError> {
    let Some(text) = read_text(root, &document.path)? else {
        return Ok(None);
    };
    crate::json_text::parse_value(text.as_bytes())
        .map(Some)
        .map_err(|source| DocumentError::Json {
            path: document.path.clone(),
            source,
        })
}

/// The kind a document names. Manifest validation refuses an undeclared
/// kind, so a miss means the registry and the manifest disagree.
fn registered_kind<'a>(
    kinds: &'a KindRegistry,
    id: &str,
) -> Result<&'a kinds::Kind, DocumentError> {
    kinds.get(id).ok_or_else(|| {
        DocumentError::Invalid(format!(
            "unknown document kind {id:?}. Declare a game kind under \"game\" in steelgum.json"
        ))
    })
}

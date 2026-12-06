//! The checks a document must pass before it is written.

use std::path::{Component, Path};

use serde_json::Value;

use super::files::read_text;
use super::{DataDocument, Document, DocumentError, DocumentKind, FILE_PLACEHOLDER};
use crate::kinds::{self, KindContext, KindRegistry, Location};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use steelgum_platform::error_chain::ErrorChain;

/// Check the `data_documents` declarations in the manifest.
pub fn validate_declarations(documents: &[DataDocument]) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    for document in documents {
        let id = &document.id;
        if !crate::identity::valid_label(id) || !ids.insert(id) || document.label.trim().is_empty()
        {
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
        if let Some(kind) = &document.kind {
            validate_kind_declaration(document, kind)?;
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

fn validate_kind_declaration(document: &DataDocument, kind: &str) -> Result<(), String> {
    let id = &document.id;
    let engine = kinds::engine().map_err(|error| ErrorChain(&error).to_string())?;
    let registered = engine.get(kind).ok_or_else(|| {
        let known: Vec<&str> = engine.iter().map(kinds::Kind::id).collect();
        format!(
            "data document {id:?} names unknown kind {kind:?}. Registered kinds: {}",
            known.join(", ")
        )
    })?;
    match registered.location() {
        Location::Declared => {}
        Location::Fixed(path) | Location::Folder(path) => {
            return Err(format!(
                "data document {id:?}: kind {kind:?} lives at {path} and needs no entry"
            ));
        }
        Location::Scenes => {
            return Err(format!(
                "data document {id:?}: kind {kind:?} is a scene, which the project finds by its scene folders and needs no entry"
            ));
        }
        Location::Patterns(patterns) => {
            return Err(format!(
                "data document {id:?}: files of kind {kind:?} are found by name ({}) and need no entry",
                patterns.join(", ")
            ));
        }
        Location::UserState(place) => {
            return Err(format!(
                "data document {id:?}: kind {kind:?} is per-user state in {place}, never project data"
            ));
        }
    }
    if document.schema.is_some() {
        return Err(format!(
            "data document {id:?} takes its schema from kind {kind:?}; remove schema"
        ));
    }
    Ok(())
}

pub(super) fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

/// Check a document of a registered kind at its current version.
pub(super) fn check_kind(
    kinds: &KindRegistry,
    root: &Path,
    document: &Document,
    value: Value,
) -> Result<Value, DocumentError> {
    let Some(id) = document.kind_id() else {
        return Ok(value);
    };
    let kind = kinds
        .get(id)
        .ok_or_else(|| DocumentError::Invalid(format!("unknown document kind {id:?}")))?;
    let context = KindContext {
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

/// The engine's own rules for the manifest and playtest routes.
pub(super) fn check_engine_rules(
    root: &Path,
    document: &Document,
    text: &str,
) -> Result<(), DocumentError> {
    match document.kind {
        DocumentKind::Manifest => {
            ProjectManifest::parse(&root.join(MANIFEST_FILE), text.as_bytes())?;
            Ok(())
        }
        DocumentKind::Playtest => crate::playtest::validate_route(root, &document.path, text)
            .map_err(|error| {
                DocumentError::Invalid(format!(
                    "{}: {}",
                    document.path.display(),
                    ErrorChain(&error)
                ))
            }),
        DocumentKind::Registered(_) | DocumentKind::Data(_) => Ok(()),
    }
}

/// The JSON Schema file a game ships for its data, checked for supported keywords.
pub(super) fn load_schema(
    root: &Path,
    rules: &DataDocument,
) -> Result<Option<Value>, DocumentError> {
    let Some(schema_path) = &rules.schema else {
        return Ok(None);
    };
    let text = read_text(root, schema_path)?.ok_or_else(|| DocumentError::Missing {
        path: schema_path.clone(),
    })?;
    let schema =
        crate::json_text::parse_value(text.as_bytes()).map_err(|source| DocumentError::Json {
            path: schema_path.clone(),
            source,
        })?;
    crate::json_schema::check_schema(&schema).map_err(|problem| {
        DocumentError::Invalid(format!("{}: {problem}", schema_path.display()))
    })?;
    Ok(Some(schema))
}

/// Check a value against the JSON Schema file a game ships for its data.
pub(super) fn check_schema(
    root: &Path,
    rules: &DataDocument,
    path: &Path,
    value: &Value,
) -> Result<(), DocumentError> {
    let Some(schema) = load_schema(root, rules)? else {
        return Ok(());
    };
    crate::json_schema::validate(&schema, value).map_err(|problems| DocumentError::Schema {
        path: path.to_owned(),
        problems: problems
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    })
}

//! The checks a document must pass before it is written.

use std::path::{Component, Path};

use serde_json::Value;

use super::{DataDocument, Document, DocumentError, DocumentKind, FILE_PLACEHOLDER};
use crate::kinds::{self, ENGINE_NAMESPACE, KindContext, KindRegistry, Location, ProjectGame};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use steelgum_platform::error_chain::ErrorChain;

/// Check the `data_documents` declarations in the manifest. Each names a
/// registered kind: an engine kind listed in `data_documents`, or one of
/// the kinds `game` declares.
pub fn validate_declarations(
    documents: &[DataDocument],
    game: Option<&ProjectGame>,
) -> Result<(), String> {
    let mut ids = std::collections::HashSet::new();
    for document in documents {
        let id = &document.id;
        if !crate::identity::valid_label(id) || !ids.insert(id) || document.label.trim().is_empty()
        {
            return Err(format!(
                "data document {id:?} needs a unique stable ID and a label"
            ));
        }
        let paths = [&document.path, &document.folder];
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
        if document.folder.as_deref() == Some(Path::new(crate::playtest::ROUTE_DIRECTORY)) {
            return Err(format!(
                "data document {id:?}: {} holds playtest routes, which the project finds without an entry",
                crate::playtest::ROUTE_DIRECTORY
            ));
        }
        validate_kind_declaration(document, game)?;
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

fn validate_kind_declaration(
    document: &DataDocument,
    game: Option<&ProjectGame>,
) -> Result<(), String> {
    let (id, kind) = (&document.id, document.kind.as_str());
    let in_engine = kind
        .strip_prefix(ENGINE_NAMESPACE)
        .is_some_and(|name| name.starts_with('.'));
    if !in_engine {
        return validate_game_kind(id, kind, game);
    }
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
        Location::Exchange(channel) => {
            return Err(format!(
                "data document {id:?}: kind {kind:?} passes between Steelgum programs ({channel}) during a run, never project data"
            ));
        }
    }
    Ok(())
}

/// A kind outside the engine's namespace must be one the game declares.
fn validate_game_kind(id: &str, kind: &str, game: Option<&ProjectGame>) -> Result<(), String> {
    let Some(game) = game else {
        return Err(format!(
            "data document {id:?} names kind {kind:?}, but steelgum.json declares no game. Add \"game\": {{\"id\": \"GAME\", \"kinds\": [{{\"id\": \"GAME.NAME\", \"version\": 1}}]}} with the kind's schema at schemas/GAME.NAME/v1.json (docs/data-formats.md, Game kinds)"
        ));
    };
    if game.kinds.iter().any(|declared| declared.id == kind) {
        return Ok(());
    }
    let game_id = &game.id;
    Err(format!(
        "data document {id:?} names kind {kind:?}, which game {game_id:?} does not declare. Add {{\"id\": \"{game_id}.NAME\", \"version\": 1}} to game.kinds with its schema at schemas/{game_id}.NAME/v1.json (docs/data-formats.md, Game kinds)"
    ))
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

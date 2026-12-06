//! Game kinds: the versioned data formats a game defines without Rust.
//!
//! A game names itself and its kinds in `steelgum.json`:
//!
//! ```json
//! "game": {
//!   "id": "groundsector",
//!   "kinds": [{"id": "groundsector.arsenal-catalogue", "version": 1}]
//! }
//! ```
//!
//! A game kind's ID is `GAME.NAME`, where `GAME` is the game's `id`. The
//! `steelgum` namespace belongs to the engine. Its current schema is the
//! committed snapshot `schemas/<kind id>/v<version>.json` in the project,
//! the same history folder engine kinds keep, so the snapshot is the
//! format. The schema's `title` and `description` are the kind's label and
//! description for agents, and it declares the header exactly as
//! [`super::header`] writes it for engine kinds.
//!
//! Game kinds have no migrations yet: a game kind stays at version 1 until
//! data-only migrations exist (a Tool request in `docs/agent-interface.md`).
//! [`validate`] checks the declaration alone, as the manifest's rules do;
//! [`KindRegistry::project`] reads each schema and registers the kind.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use super::history::{EXAMPLE_FILE, SCHEMAS_FOLDER, kind_folder, snapshot_path};
use super::{
    ENGINE_NAMESPACE, EngineKindsError, Kind, KindRegistry, Location, Origin, Scope, TextLayout,
    Unheaded, header,
};
use steelgum_platform::error_chain::ErrorChain;

/// The game a project holds: its ID and the document kinds it defines.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectGame {
    /// The game's ID and the namespace of its kinds, such as `groundsector`.
    /// Lowercase letters, digits, `-` and `_`. `steelgum` is the engine's.
    pub id: String,
    /// The game's own document kinds. Each kind's schema is
    /// `schemas/<kind id>/v<version>.json` in the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<GameKindDeclaration>,
}

/// One kind a game defines.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameKindDeclaration {
    /// `GAME.NAME`, such as `groundsector.arsenal-catalogue`.
    pub id: String,
    /// The current version. Game kinds stay at 1 until data-only migrations exist.
    pub version: u32,
}

/// The only version a game kind may have until data-only migrations exist.
pub const GAME_KIND_VERSION: u32 = 1;

/// Why a project's kinds could not be registered.
#[derive(Debug, Error)]
pub enum ProjectKindsError {
    #[error(transparent)]
    Engine(#[from] EngineKindsError),
    #[error("game kind {kind}: {reason}")]
    Game { kind: String, reason: String },
}

/// Check a game declaration without reading its schemas.
pub fn validate(game: &ProjectGame) -> Result<(), String> {
    let id = &game.id;
    if id == ENGINE_NAMESPACE {
        return Err(format!(
            "game ID {id:?} is reserved for the engine's kinds; choose the game's own ID"
        ));
    }
    if !crate::identity::valid_label(id) {
        return Err(format!(
            "game ID {id:?} must use only lowercase letters, digits, - and _"
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for kind in &game.kinds {
        let kind_id = &kind.id;
        let engine_prefix = format!("{ENGINE_NAMESPACE}.");
        if kind_id.starts_with(&engine_prefix) {
            return Err(format!(
                "game kind {kind_id:?}: the {ENGINE_NAMESPACE} namespace is reserved for the engine. Name it {id}.NAME"
            ));
        }
        let name = kind_id
            .strip_prefix(id.as_str())
            .and_then(|name| name.strip_prefix('.'));
        if !name.is_some_and(crate::identity::valid_label) {
            return Err(format!(
                "game kind {kind_id:?} must be {id}.NAME, where NAME uses lowercase letters, digits, - and _"
            ));
        }
        if !seen.insert(kind_id) {
            return Err(format!("game kind {kind_id:?} is declared twice"));
        }
        if kind.version != GAME_KIND_VERSION {
            return Err(format!(
                "game kind {kind_id:?} is at version {}, but game kinds stay at version {GAME_KIND_VERSION} until Steelgum runs data-only migrations (a Tool request in docs/agent-interface.md)",
                kind.version
            ));
        }
    }
    Ok(())
}

/// The project-relative path of a game kind's current schema.
pub fn schema_path(declaration: &GameKindDeclaration) -> PathBuf {
    snapshot_path(
        Path::new(SCHEMAS_FOLDER),
        &declaration.id,
        declaration.version,
    )
}

/// The project-relative paths of a game kind's committed history: the
/// schema snapshot of every version from 1 to the current one, and the
/// example of the current version. Registration reads the current
/// snapshot and the project check ([`super::history::check`]) reads the
/// rest, so a copy of the project needs all of them. Game kinds have no
/// migrations yet, so there are no step fixtures to list.
pub fn history_files(declaration: &GameKindDeclaration) -> Vec<PathBuf> {
    let schemas = Path::new(SCHEMAS_FOLDER);
    let snapshots =
        (1..=declaration.version).map(|version| snapshot_path(schemas, &declaration.id, version));
    let example = kind_folder(schemas, &declaration.id).join(EXAMPLE_FILE);
    snapshots.chain(std::iter::once(example)).collect()
}

impl KindRegistry {
    /// The engine's kinds and the game kinds `game` declares, whose
    /// schemas are read from the project at `root`. A project without a
    /// game uses the engine's kinds alone.
    pub fn project(root: &Path, game: Option<&ProjectGame>) -> Result<Self, ProjectKindsError> {
        let mut registry = Self {
            base: Some(super::engine()?),
            kinds: Vec::new(),
        };
        let Some(game) = game else {
            return Ok(registry);
        };
        validate(game).map_err(|reason| ProjectKindsError::Game {
            kind: game.id.clone(),
            reason,
        })?;
        for declaration in &game.kinds {
            let kind = game_kind(root, declaration).map_err(|reason| ProjectKindsError::Game {
                kind: declaration.id.clone(),
                reason,
            })?;
            registry.kinds.push(kind);
        }
        Ok(registry)
    }
}

/// Read and check one game kind's schema and build the kind.
fn game_kind(root: &Path, declaration: &GameKindDeclaration) -> Result<Kind, String> {
    let id = declaration.id.as_str();
    let version = declaration.version;
    let path = schema_path(declaration);
    let text = std::fs::read(root.join(&path)).map_err(|error| {
        format!(
            "could not read its schema {}: {}. Write the kind's JSON Schema there (docs/data-formats.md, Game kinds)",
            path.display(),
            ErrorChain(&error)
        )
    })?;
    let schema = crate::json_text::parse_value(&text).map_err(|error| {
        format!(
            "{} is not valid JSON: {}",
            path.display(),
            ErrorChain(&error)
        )
    })?;
    crate::json_schema::check_schema(&schema)
        .map_err(|problem| format!("{}: {problem}", path.display()))?;
    let headed =
        header::header_schema(id, version, Scope::Authored, Unheaded::None, schema.clone())
            .map_err(|problem| format!("{}: {problem}", path.display()))?;
    if headed != schema {
        return Err(format!(
            "{} must state the header as Steelgum writes it. Set \"properties\" \"kind\" to {} and \"version\" to {}",
            path.display(),
            headed["properties"]["kind"],
            headed["properties"]["version"]
        ));
    }
    let text_field = |field: &str| {
        schema
            .get(field)
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
            .ok_or_else(|| {
                format!(
                    "{} needs a top-level \"{field}\" string: the kind's {} for agents",
                    path.display(),
                    if field == "title" {
                        "label"
                    } else {
                        "description"
                    }
                )
            })
    };
    let schema_for_files = schema.clone();
    Ok(Kind {
        id: id.to_owned(),
        version,
        label: text_field("title")?,
        description: text_field("description")?,
        location: Location::Declared,
        scope: Scope::Authored,
        unheaded: Unheaded::None,
        // Game data is edited by people, so it is indented.
        layout: TextLayout::Indented,
        schema,
        migrations: Vec::new(),
        origin: Origin::Game,
        // The schema states every rule of a game kind.
        check: Box::new(|_, _| Vec::new()),
        files: Box::new(game_files(schema_for_files)),
        // A game kind has no type, so an upgrade keeps the stored key order.
        order: Box::new(|value| Ok(crate::json_text::Node::from_value(value))),
    })
}

/// A game kind's named files: every value its schema marks as a reference
/// to a file (`x-steelgum-ref` `asset` or `preview_model`), as stored.
fn game_files(
    schema: Value,
) -> impl Fn(Value) -> Result<Vec<super::NamedFile>, String> + Send + Sync {
    use crate::json_schema::identity::{SiteRole, sites};
    use crate::references::IdKind;
    move |value| {
        sites(&schema, &value)
            .into_iter()
            .filter(|site| {
                site.role == SiteRole::Reference
                    && matches!(site.kind, IdKind::Asset | IdKind::PreviewModel)
            })
            .map(|site| {
                let stored = value
                    .pointer(&site.pointer)
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{} is not a file reference", site.pointer))?;
                let uuid = crate::identity::Uuid::parse(stored)
                    .map_err(|error| format!("{}: {}", site.pointer, ErrorChain(&error)))?;
                Ok(super::NamedFile::uuid(site.pointer, uuid))
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "game_tests.rs"]
mod tests;

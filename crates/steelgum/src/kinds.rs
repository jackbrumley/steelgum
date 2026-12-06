//! Registered document kinds: the versioned data assets engine systems own.
//!
//! Every engine system that reads authored data, such as surface materials
//! today and character, camera or locomotion profiles later, registers one
//! document kind here. A kind has a stable ID, a version, a JSON Schema
//! derived from its Rust type, migrations from older shipped versions, and a
//! check for rules a schema cannot state, such as unique IDs or files that
//! must exist. Problems carry the JSON Pointer of the value at fault.
//!
//! A kind's schema marks its records with `x-steelgum-record` and the fields
//! that name records with `x-steelgum-ref` (see [`crate::json_schema::identity`]).
//! Registration rejects a mark with an unknown record kind, and
//! [`Kind::identity_sites`] lists a document's records and references.
//!
//! Every document starts with a [`FileHeader`]: `"kind"` and `"version"`
//! (see [`header`]). Tools, the editor and running games all load a kind
//! through [`Kind::load`], which accepts only the current version, so a
//! document is checked the same way wherever it is read. An older authored
//! document is refused with an error naming [`UPGRADE_COMMAND`]; only that
//! command runs [`Kind::upgrade`]. Per-user kinds upgrade through
//! [`Kind::upgrade_per_user`], and their owner writes the result back.
//!
//! Each kind's schema snapshots, migration fixtures and example live in
//! `schemas/<kind id>/`, and [`history`] checks them against the registry. `steelgum.json` lists a project's documents by kind
//! under `data_documents`; a kind with a [`Location::Fixed`] path, such as
//! `materials.json`, needs no entry.
//!
//! Registration stores each kind type-erased, so the registry does not depend
//! on where a kind comes from. A game declares its own kinds in
//! `steelgum.json` under `game` as a schema without a Rust type, in the
//! game's own ID namespace (see [`game`]); they join the registry for that
//! project only, through [`KindRegistry::project`].

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use steelgum_platform::error_chain::ErrorChain;

pub mod game;
pub mod header;
pub mod history;
mod migration;
pub mod pattern;
pub mod per_user;
mod registry;
pub mod upgrade;

pub use crate::json_schema::Problem;
pub use crate::json_schema::identity::{IdentitySite, SiteRole};
pub use game::{GameKindDeclaration, ProjectGame, ProjectKindsError};
pub use header::{FileHeader, HeaderError, Scope, UPGRADE_COMMAND, Unheaded};
pub use migration::{LabelIndex, Migration, MigrationContext};
pub use registry::{EngineKindsError, KindRegistry, engine, engine_kind, load, read_exchange};
pub use upgrade::{LEDGER_FILE, ProjectUpgrade, UpgradeError, UpgradedFile, upgrade_project};

/// The ID namespace of kinds the engine defines, as in `steelgum.surface-materials`.
pub const ENGINE_NAMESPACE: &str = "steelgum";

/// A Rust type that is a registered engine document kind.
///
/// The document is a JSON object whose top-level `kind` field holds
/// [`EngineKind::ID`] and whose `version` field holds
/// [`EngineKind::VERSION`]. The type declares both fields; registration
/// replaces their schemas with constants. A kind whose current version is
/// still listed in [`EngineKind::UNHEADED`] has no `kind` field until its
/// next version. Doc comments and `#[schemars(...)]` ranges on the type
/// become the schema an agent reads to author the document.
pub trait EngineKind: Serialize + DeserializeOwned + JsonSchema {
    /// `steelgum.NAME`, where NAME uses lowercase letters, digits, `-` and `_`.
    const ID: &'static str;
    const VERSION: u32;
    const LABEL: &'static str;
    /// What the document configures, for agents choosing a kind.
    const DESCRIPTION: &'static str;
    const LOCATION: Location;
    /// Whether files are authored project data or per-user state.
    const SCOPE: Scope;
    /// Which shipped versions stored less than the full header.
    const UNHEADED: Unheaded;
    /// How a tool lays out the text of a document it writes. Documents
    /// people read and diff are indented; bulk data, such as baked
    /// geometry, is compact. Every kind states it.
    const LAYOUT: TextLayout;

    /// Steps that raise older shipped versions to the next one.
    fn migrations() -> Vec<Migration> {
        Vec::new()
    }

    /// Rules the schema cannot express. An empty list means the document is valid.
    fn check(&self, context: &KindContext<'_>) -> Vec<Problem>;

    /// Every project file the document reads, such as a sound bank's clips,
    /// with the JSON Pointer that names it. Files a document writes, such as
    /// a recipe's outputs, are not listed. Every kind answers, so a copy of
    /// a project's playable files cannot miss a kind's files. A reference
    /// is reported as the document stores it, a path or a file UUID;
    /// [`crate::identity::project_files::ProjectFiles`] resolves UUIDs.
    fn named_files(&self) -> Vec<NamedFile>;
}

/// A project file a document reads, and where the document names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedFile {
    pub pointer: String,
    pub file: FileRef,
}

/// How a document names a file it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileRef {
    /// By path, relative to `base`.
    Path { path: PathBuf, base: FileBase },
    /// By the file's UUID: its `.uid` sidecar's, or its own for a file
    /// that stores one, such as a preview model.
    Uuid(crate::identity::Uuid),
}

impl NamedFile {
    /// A file named by its path relative to `base`.
    pub fn path(pointer: String, path: PathBuf, base: FileBase) -> Self {
        Self {
            pointer,
            file: FileRef::Path { path, base },
        }
    }

    /// A file named by its UUID.
    pub fn uuid(pointer: String, uuid: crate::identity::Uuid) -> Self {
        Self {
            pointer,
            file: FileRef::Uuid(uuid),
        }
    }
}

/// The folder a [`NamedFile`] path is relative to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileBase {
    /// The project folder.
    Project,
    /// The assets folder `steelgum.json` names under `assets`, which the
    /// game's renderer loads images from.
    Assets,
}

/// How a tool lays out the text of a document it writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextLayout {
    /// Nested containers on their own lines, and an edit keeps every
    /// unchanged span of text, so a Git diff shows only the edit.
    Indented,
    /// One line of JSON, rewritten whole on every edit. For bulk data that
    /// nobody reads line by line, where indentation would multiply the size.
    Compact,
}

/// The top-level member a kind whose files carry their own identity
/// stores the file's UUID in, such as a preview model's or the manifest's.
pub const FILE_UUID_FIELD: &str = "uuid";

/// Where a project keeps documents of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// One file at a fixed project-relative path, found without a manifest entry.
    Fixed(&'static str),
    /// Files the project lists in `steelgum.json` `data_documents` with this kind.
    Declared,
    /// Files found by name, as glob patterns such as `**/*.clip.json` or
    /// `**/*.uid` for sidecars.
    Patterns(&'static [&'static str]),
    /// JSON files directly inside this project folder, such as playtest routes.
    Folder(&'static str),
    /// Scene files: the manifest's starting scene, every JSON file under
    /// `scenes/`, and scene files beside the starting scene.
    Scenes,
    /// Files in one person's state or config folder, outside every project,
    /// which their owner finds. The text says where, for agents.
    UserState(&'static str),
    /// Never a file a project or a person keeps: one Steelgum program
    /// writes it and another reads it during a run, such as a line on a
    /// game's standard error. The text says where it travels, for agents.
    /// Only [`Scope::Exchange`] kinds use it.
    Exchange(&'static str),
}

/// What a kind's check may consult besides the document.
pub struct KindContext<'a> {
    /// The project folder, for checking files the document names.
    pub root: &'a Path,
    /// The document's project-relative path.
    pub document: &'a Path,
    /// Whether the check opens the files the document names.
    pub named_files: NamedFiles,
}

/// Whether a kind's check opens the files a document names, such as a
/// sound bank's clips or a material library's textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedFiles {
    /// Open and check them, as authoring tools, validation and play do.
    Check,
    /// Check the document's own data only, for runs that use none of its
    /// files, such as rules-only playtests, headless runs and the project
    /// upgrade. Sound banks, surface material libraries and asset looks
    /// honour it.
    Skip,
}

impl KindContext<'_> {
    /// The context migrations of the same per-user document see. Per-user
    /// files belong to no project, so it holds no project UUID.
    pub fn migration(&self) -> MigrationContext<'_> {
        MigrationContext::without_project(self.document)
    }
}

/// Why a document is not a valid document of its kind.
#[derive(Clone, Debug, PartialEq)]
pub struct KindError {
    pub kind: String,
    pub problems: Vec<Problem>,
}

impl std::fmt::Display for KindError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "not a valid {} document:", self.kind)?;
        for problem in &self.problems {
            write!(formatter, "\n{problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for KindError {}

/// A document raised to the kind's current version by its migrations.
#[derive(Clone, Debug, PartialEq)]
pub struct Upgraded {
    pub value: Value,
    /// The version the document was stored in, when a migration raised it.
    pub migrated_from: Option<u32>,
}

/// Who defines a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Steelgum, from a Rust type: `steelgum.NAME`.
    Engine,
    /// The project's game, from a schema in its `schemas/` folder:
    /// `GAME.NAME`.
    Game,
}

type Checker = dyn Fn(Value, &KindContext<'_>) -> Vec<Problem> + Send + Sync;
type FileLister = dyn Fn(Value) -> Result<Vec<NamedFile>, String> + Send + Sync;
/// The key order the kind's type writes a document in, for writing an
/// upgraded document with new members where the type puts them.
type Orderer = dyn Fn(&Value) -> Result<crate::json_text::Node, String> + Send + Sync;

/// A registered kind, independent of the Rust type that defined it.
pub struct Kind {
    id: String,
    version: u32,
    label: String,
    description: String,
    location: Location,
    scope: Scope,
    unheaded: Unheaded,
    layout: TextLayout,
    schema: Value,
    migrations: Vec<Migration>,
    origin: Origin,
    check: Box<Checker>,
    files: Box<FileLister>,
    order: Box<Orderer>,
}

impl Kind {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn location(&self) -> Location {
        self.location
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn unheaded(&self) -> Unheaded {
        self.unheaded
    }

    pub fn layout(&self) -> TextLayout {
        self.layout
    }

    /// Whether a document of this kind holds its own file UUID in a
    /// required top-level `uuid` member, so a tool that creates the file
    /// mints it and an edit never changes it.
    pub fn carries_file_uuid(&self) -> bool {
        let required = self.schema["required"]
            .as_array()
            .is_some_and(|names| names.iter().any(|name| name == FILE_UUID_FIELD));
        required && self.schema["properties"].get(FILE_UUID_FIELD).is_some()
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The migration steps, in the order registered.
    pub fn migrations(&self) -> &[Migration] {
        &self.migrations
    }

    /// The JSON Schema (draft 2020-12) a document of this kind must match.
    pub fn schema(&self) -> &Value {
        &self.schema
    }

    /// A summary for agents: everything but the schema.
    pub fn summary(&self) -> Value {
        json!({
            "id": self.id,
            "version": self.version,
            "label": self.label,
            "description": self.description,
            "location": match self.location {
                Location::Fixed(path) => json!({"path": path}),
                Location::Declared => json!("declared in steelgum.json data_documents"),
                Location::Patterns(patterns) => json!({"patterns": patterns}),
                Location::Folder(folder) => json!({"folder": folder}),
                Location::Scenes => json!(
                    "the starting scene, every JSON file under scenes/, and scene files beside the starting scene"
                ),
                Location::UserState(place) => json!({"user_state": place}),
                Location::Exchange(channel) => json!({"exchange": channel}),
            },
        })
    }

    /// The summary with the schema, for authoring a new document.
    pub fn describe(&self) -> Value {
        let mut description = self.summary();
        description["schema"] = self.schema.clone();
        description
    }

    /// Every record and reference the schema marks in a document of this
    /// kind. Call it on a document [`Kind::load`] accepted.
    pub fn identity_sites(&self, value: &Value) -> Vec<IdentitySite> {
        crate::json_schema::identity::sites(&self.schema, value)
    }

    /// The version a document of this kind stores, read from its header.
    pub fn stored_version(&self, value: &Value) -> Result<u32, KindError> {
        header::stored_version(&self.id, self.unheaded, value).map_err(|error| self.header(&error))
    }

    /// Accept only a document at the current version. An older authored
    /// document names the upgrade command; Steelgum never upgrades it in
    /// memory. An exchange document of any other version, or without the
    /// header, came from another Steelgum build, and the error says so.
    pub fn require_current(&self, value: &Value) -> Result<(), KindError> {
        let mismatch = |error: HeaderError| Err(self.header(&error));
        let stored = match header::stored_version(&self.id, self.unheaded, value) {
            Ok(stored) => stored,
            // Exchange kinds are headed from version 1, so a file without
            // `kind` predates the kind, whatever `version` it stores.
            Err(HeaderError::MissingKind) if self.scope == Scope::Exchange => {
                return mismatch(HeaderError::OtherBuild {
                    kind: self.id.clone(),
                    found: None,
                    current: self.version,
                });
            }
            Err(error) => return mismatch(error),
        };
        match stored.cmp(&self.version) {
            std::cmp::Ordering::Equal => Ok(()),
            _ if self.scope == Scope::Exchange => mismatch(HeaderError::OtherBuild {
                kind: self.id.clone(),
                found: Some(stored),
                current: self.version,
            }),
            std::cmp::Ordering::Greater => mismatch(HeaderError::Newer {
                kind: self.id.clone(),
                version: stored,
                current: self.version,
            }),
            std::cmp::Ordering::Less => mismatch(HeaderError::Older {
                kind: self.id.clone(),
                version: stored,
                current: self.version,
            }),
        }
    }

    /// Raise a document to the current version through every migration
    /// step, without checking the result. Only the project upgrade, the
    /// migration fixture checks and [`Kind::upgrade_per_user`] call it.
    pub fn upgrade(
        &self,
        mut value: Value,
        context: &MigrationContext<'_>,
    ) -> Result<Upgraded, KindError> {
        let stored = self.stored_version(&value)?;
        if stored > self.version {
            return Err(self.header(&HeaderError::Newer {
                kind: self.id.clone(),
                version: stored,
                current: self.version,
            }));
        }
        for from in stored..self.version {
            value = self.step(value, from, context)?;
        }
        Ok(Upgraded {
            value,
            migrated_from: (stored < self.version).then_some(stored),
        })
    }

    /// Apply the one migration step from version `from` to `from + 1`, then
    /// write the new header. The migration fixture checks run steps one at
    /// a time.
    pub fn step(
        &self,
        mut value: Value,
        from: u32,
        context: &MigrationContext<'_>,
    ) -> Result<Value, KindError> {
        let step = self
            .migrations
            .iter()
            .find(|migration| migration.from == from)
            .ok_or_else(|| {
                self.problem(
                    "/version",
                    format!("Steelgum cannot upgrade version {from} documents"),
                )
            })?;
        (step.upgrade)(&mut value, context).map_err(|message| {
            self.problem(
                "",
                format!("upgrading version {from} to {}: {message}", from + 1),
            )
        })?;
        let object = value.as_object_mut().ok_or_else(|| {
            self.problem("", format!("upgrading version {from} left no JSON object"))
        })?;
        if self.unheaded.is_headed(from + 1) {
            object.insert(header::KIND_FIELD.into(), json!(self.id));
        }
        object.insert(header::VERSION_FIELD.into(), json!(from + 1));
        Ok(value)
    }

    /// The text of an upgraded document: `original` with only what the
    /// migration changed rewritten, so a reviewer's diff shows only that.
    /// New members land where the kind's type writes them, `kind` and
    /// `version` first; fields the type does not list keep their place.
    pub fn write_text(&self, original: &str, upgraded: &Value) -> Result<String, KindError> {
        use crate::json_text::{Node, Numbers, rewrite};
        let order = (self.order)(upgraded).map_err(|message| {
            self.problem(
                "",
                format!("the upgraded document does not fit its type: {message}"),
            )
        })?;
        let node = Node::ordered_like(upgraded, &order);
        rewrite(original, &node, Numbers::Exact)
            .map_err(|error| self.problem("", ErrorChain(&error).to_string()))
    }

    /// Check a document at the current version against the schema and the
    /// kind's rules. Any other version is an error.
    pub fn load(&self, value: Value, context: &KindContext<'_>) -> Result<Value, KindError> {
        self.require_current(&value)?;
        self.check_current(value, context)
    }

    /// Every project file a current document reads ([`EngineKind::named_files`]),
    /// after checking it as [`Kind::load`] does.
    pub fn named_files(
        &self,
        value: Value,
        context: &KindContext<'_>,
    ) -> Result<Vec<NamedFile>, KindError> {
        let value = self.load(value, context)?;
        (self.files)(value).map_err(|message| self.problem("", message))
    }

    /// Read an exchange document another Steelgum program wrote: accept only
    /// the current version, check it against the schema and decode it. The
    /// owner applies its own rules afterwards, since an exchange document
    /// belongs to no project folder a [`KindContext`] could name.
    pub fn read_exchange<T: DeserializeOwned>(&self, value: Value) -> Result<T, KindError> {
        if self.scope != Scope::Exchange {
            return Err(self.problem(
                "/kind",
                format!(
                    "{} is not an exchange kind; read it through its own loader",
                    self.id
                ),
            ));
        }
        self.require_current(&value)?;
        crate::json_schema::validate(&self.schema, &value).map_err(|problems| KindError {
            kind: self.id.clone(),
            problems,
        })?;
        serde_json::from_value(value)
            .map_err(|error| self.problem("", ErrorChain(&error).to_string()))
    }

    /// [`Kind::read_exchange`] on JSON text, which names each member once.
    pub fn read_exchange_text<T: DeserializeOwned>(&self, text: &[u8]) -> Result<T, KindError> {
        let value = crate::json_text::parse_value(text)
            .map_err(|error| self.problem("", format!("not valid JSON: {}", ErrorChain(&error))))?;
        self.read_exchange(value)
    }

    /// Load a per-user document, upgrading an older version. The caller
    /// writes an upgraded document back at once and reports the upgrade.
    /// `project` is the UUID of the project whose records the file names,
    /// such as the game whose input actions a player rebound, or `None` for
    /// a file that names no project records.
    pub fn upgrade_per_user(
        &self,
        value: Value,
        context: &KindContext<'_>,
        project: Option<crate::identity::Uuid>,
    ) -> Result<Upgraded, KindError> {
        if self.scope != Scope::PerUser {
            return Err(self.problem(
                "/version",
                format!(
                    "{} is authored project data, which only `{UPGRADE_COMMAND}` upgrades",
                    self.id
                ),
            ));
        }
        let migration = match project {
            Some(project) => MigrationContext::in_project(context.document, project),
            None => context.migration(),
        };
        let upgraded = self.upgrade(value, &migration)?;
        Ok(Upgraded {
            value: self.check_current(upgraded.value, context)?,
            migrated_from: upgraded.migrated_from,
        })
    }

    fn check_current(&self, value: Value, context: &KindContext<'_>) -> Result<Value, KindError> {
        crate::json_schema::validate(&self.schema, &value).map_err(|problems| KindError {
            kind: self.id.clone(),
            problems,
        })?;
        let problems = (self.check)(value.clone(), context);
        if !problems.is_empty() {
            return Err(KindError {
                kind: self.id.clone(),
                problems,
            });
        }
        Ok(value)
    }

    fn header(&self, error: &HeaderError) -> KindError {
        // A game kind never shipped without its header, so no upgrade adds
        // one: the fix is to write it.
        let missing = matches!(
            error,
            HeaderError::MissingKind | HeaderError::MissingVersion
        );
        let problem = match self.origin {
            Origin::Game if missing => HeaderError::MissingHeader {
                kind: self.id.clone(),
                version: self.version,
            }
            .problem(),
            Origin::Engine | Origin::Game => error.problem(),
        };
        KindError {
            kind: self.id.clone(),
            problems: vec![problem],
        }
    }

    fn problem(&self, pointer: &str, message: impl Into<String>) -> KindError {
        KindError {
            kind: self.id.clone(),
            problems: vec![Problem {
                pointer: pointer.to_owned(),
                message: message.into(),
            }],
        }
    }
}

#[cfg(test)]
mod exchange_tests;
#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod loader_fuzz_tests;
#[cfg(test)]
mod migration_property_tests;
#[cfg(test)]
mod tests;

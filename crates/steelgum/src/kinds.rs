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
//! on where a kind comes from. Games will later declare their own kinds in
//! their runner declaration as a schema without a Rust type; those join the
//! registry for one project, under the game's own ID namespace.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub mod header;
pub mod history;

pub use crate::json_schema::Problem;
pub use crate::json_schema::identity::{IdentitySite, SiteRole};
pub use header::{FileHeader, HeaderError, Scope, UPGRADE_COMMAND, Unheaded};
use steelgum_platform::error_chain::ErrorChain;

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

    /// Steps that raise older shipped versions to the next one.
    fn migrations() -> Vec<Migration> {
        Vec::new()
    }

    /// Rules the schema cannot express. An empty list means the document is valid.
    fn check(&self, context: &KindContext<'_>) -> Vec<Problem>;

    /// Every project file the document reads, such as a sound bank's clips,
    /// with the JSON Pointer that names it. Files a document writes, such as
    /// a recipe's outputs, are not listed. Every kind answers, so a copy of
    /// a project's playable files cannot miss a kind's files.
    fn named_files(&self) -> Vec<NamedFile>;
}

/// A project file a document reads, and where the document names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedFile {
    pub pointer: String,
    pub path: PathBuf,
    pub base: FileBase,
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

/// Where a project keeps documents of a kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// One file at a fixed project-relative path, found without a manifest entry.
    Fixed(&'static str),
    /// Files the project lists in `steelgum.json` `data_documents` with this kind.
    Declared,
}

/// One migration step: it rewrites a document of version `from` into the
/// shape of version `from + 1`. The registry then sets `version` itself,
/// and `kind` when version `from + 1` stores the full header.
#[derive(Clone, Copy)]
pub struct Migration {
    pub from: u32,
    pub upgrade: fn(&mut Value, &MigrationContext<'_>) -> Result<(), String>,
}

/// What a migration step may consult besides the document.
///
/// The identity migration in `docs/data-formats.md` adds the project UUID and
/// the index of the labels records had before it, so a kind derives the
/// same record UUIDs as the rest of the project.
#[derive(Clone, Copy, Debug)]
pub struct MigrationContext<'a> {
    /// The document's project-relative path: the scope of its records' labels.
    pub document: &'a Path,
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
    /// files, such as rules-only playtests and headless runs. Sound banks
    /// and surface material libraries honour it.
    Skip,
}

impl KindContext<'_> {
    /// The context migrations of the same document see.
    pub fn migration(&self) -> MigrationContext<'_> {
        MigrationContext {
            document: self.document,
        }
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

type Checker = dyn Fn(Value, &KindContext<'_>) -> Vec<Problem> + Send + Sync;
type FileLister = dyn Fn(Value) -> Result<Vec<NamedFile>, String> + Send + Sync;

/// A registered kind, independent of the Rust type that defined it.
pub struct Kind {
    id: String,
    version: u32,
    label: String,
    description: String,
    location: Location,
    scope: Scope,
    unheaded: Unheaded,
    schema: Value,
    migrations: Vec<Migration>,
    check: Box<Checker>,
    files: Box<FileLister>,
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
    /// document names the upgrade command; Steelgum never upgrades it in memory.
    pub fn require_current(&self, value: &Value) -> Result<(), KindError> {
        let stored = self.stored_version(value)?;
        let mismatch = |error: HeaderError| Err(self.header(&error));
        match stored.cmp(&self.version) {
            std::cmp::Ordering::Equal => Ok(()),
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

    /// Load a per-user document, upgrading an older version. The caller
    /// writes an upgraded document back at once and reports the upgrade.
    pub fn upgrade_per_user(
        &self,
        value: Value,
        context: &KindContext<'_>,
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
        let upgraded = self.upgrade(value, &context.migration())?;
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
        KindError {
            kind: self.id.clone(),
            problems: vec![error.problem()],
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

/// The kinds a project can use.
#[derive(Default)]
pub struct KindRegistry {
    kinds: Vec<Kind>,
}

impl KindRegistry {
    /// Register an engine kind, deriving its schema and checking that the
    /// schema uses only keywords Steelgum validates.
    pub fn register<T: EngineKind>(&mut self) -> Result<(), String> {
        let id = T::ID;
        let name = id
            .strip_prefix(ENGINE_NAMESPACE)
            .and_then(|name| name.strip_prefix('.'));
        if !name.is_some_and(crate::identity::valid_label) {
            return Err(format!(
                "kind ID {id:?} must be {ENGINE_NAMESPACE}.NAME with a lowercase NAME"
            ));
        }
        if self.get(id).is_some() {
            return Err(format!("kind {id:?} is registered twice"));
        }
        if let Location::Fixed(path) = T::LOCATION {
            crate::project::validate_relative(Path::new(path))
                .map_err(|error| format!("kind {id:?} path {path:?}: {}", ErrorChain(&error)))?;
            if self.fixed(Path::new(path)).is_some() {
                return Err(format!("two kinds claim {path}"));
            }
        }
        let migrations = T::migrations();
        for migration in &migrations {
            let repeated = migrations
                .iter()
                .filter(|other| other.from == migration.from)
                .count()
                > 1;
            if migration.from >= T::VERSION || repeated {
                return Err(format!(
                    "kind {id:?} has a repeated or future migration from version {}",
                    migration.from
                ));
            }
        }
        // The chain is contiguous: every shipped version has its step.
        if let Some(from) = (1..T::VERSION).find(|from| !migrations.iter().any(|m| m.from == *from))
        {
            return Err(format!(
                "kind {id:?} has no migration from version {from}; every version from 1 needs one"
            ));
        }
        check_unheaded(id, T::VERSION, T::UNHEADED)?;
        let schema = header_schema(
            id,
            T::VERSION,
            T::UNHEADED,
            schemars::schema_for!(T).to_value(),
        )?;
        crate::json_schema::check_schema(&schema).map_err(|problem| {
            format!("kind {id:?} derives a schema Steelgum cannot check: {problem}")
        })?;
        self.kinds.push(Kind {
            id: id.to_owned(),
            version: T::VERSION,
            label: T::LABEL.to_owned(),
            description: T::DESCRIPTION.to_owned(),
            location: T::LOCATION,
            scope: T::SCOPE,
            unheaded: T::UNHEADED,
            schema,
            migrations,
            check: Box::new(|value, context| match serde_json::from_value::<T>(value) {
                Ok(document) => document.check(context),
                Err(error) => vec![Problem {
                    pointer: String::new(),
                    message: ErrorChain(&error).to_string(),
                }],
            }),
            files: Box::new(|value| {
                serde_json::from_value::<T>(value)
                    .map(|document| document.named_files())
                    .map_err(|error| ErrorChain(&error).to_string())
            }),
        });
        Ok(())
    }

    /// The kind a full-header document names, for a file found without a
    /// known location. The caller then checks its version.
    pub fn identify(&self, value: &Value) -> Result<&Kind, HeaderError> {
        let header = FileHeader::read(value)?;
        self.get(&header.kind)
            .ok_or(HeaderError::UnknownKind(header.kind))
    }

    pub fn get(&self, id: &str) -> Option<&Kind> {
        self.kinds.iter().find(|kind| kind.id == id)
    }

    /// The kind that owns a fixed project path, such as `materials.json`.
    pub fn fixed(&self, path: &Path) -> Option<&Kind> {
        self.kinds.iter().find(
            |kind| matches!(kind.location, Location::Fixed(fixed) if Path::new(fixed) == path),
        )
    }

    pub fn iter(&self) -> impl Iterator<Item = &Kind> {
        self.kinds.iter()
    }
}

/// Check that a kind's record of unheaded versions fits its version.
fn check_unheaded(id: &str, version: u32, unheaded: Unheaded) -> Result<(), String> {
    match unheaded.through() {
        Some(through) if through == 0 || through > version => Err(format!(
            "kind {id:?} lists unheaded versions through {through}, outside 1 to {version}"
        )),
        _ => Ok(()),
    }
}

/// Replace the derived schemas of the header fields with constants, and
/// require both. A kind whose current version is unheaded has no `kind`.
fn header_schema(
    id: &str,
    version: u32,
    unheaded: Unheaded,
    mut schema: Value,
) -> Result<Value, String> {
    let headed = unheaded.is_headed(version);
    let fields: &[&str] = if headed {
        &[header::KIND_FIELD, header::VERSION_FIELD]
    } else {
        &[header::VERSION_FIELD]
    };
    let required = schema.get("required").and_then(Value::as_array);
    for field in fields {
        let listed = required.is_some_and(|names| names.iter().any(|name| name == field));
        if !listed {
            return Err(format!(
                "kind {id:?} needs a required top-level {field} field"
            ));
        }
    }
    if !headed && schema.pointer("/properties/kind").is_some() {
        return Err(format!(
            "kind {id:?} version {version} is listed as unheaded but declares a kind field"
        ));
    }
    let property = |field: &str| format!("/properties/{field}");
    *schema
        .pointer_mut(&property(header::VERSION_FIELD))
        .ok_or_else(|| format!("kind {id:?} needs a top-level version field"))? = json!({
        "const": version,
        "description": format!("The document version. Steelgum reads only this version; `{UPGRADE_COMMAND}` raises older files."),
    });
    if headed {
        *schema
            .pointer_mut(&property(header::KIND_FIELD))
            .ok_or_else(|| format!("kind {id:?} needs a top-level kind field"))? = json!({
            "const": id,
            "description": "The document kind. Every Steelgum file names its kind.",
        });
    }
    Ok(schema)
}

/// Every engine kind. A new engine system adds its type here.
fn register_engine_kinds(registry: &mut KindRegistry) -> Result<(), String> {
    registry.register::<crate::materials::MaterialLibrary>()?;
    registry.register::<crate::look::AssetLook>()?;
    registry.register::<crate::audio::SoundBank>()?;
    registry.register::<crate::camera::CameraProfile>()?;
    registry.register::<crate::character::CharacterProfile>()?;
    registry.register::<crate::recipe::Recipe>()?;
    Ok(())
}

/// Steelgum's own kinds did not register: a defect in Steelgum, not in the
/// project. `kinds::tests` registers them, so the test suite catches it.
#[derive(Clone, Debug, thiserror::Error)]
#[error("Steelgum's document kinds are invalid: {0}")]
pub struct EngineKindsError(String);

/// The engine's kinds, registered once.
pub fn engine() -> Result<&'static KindRegistry, EngineKindsError> {
    static ENGINE: OnceLock<Result<KindRegistry, EngineKindsError>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            let mut registry = KindRegistry::default();
            register_engine_kinds(&mut registry).map_err(EngineKindsError)?;
            Ok(registry)
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// The engine kind a type registered, for typed loading.
pub fn engine_kind<T: EngineKind>() -> Result<&'static Kind, EngineKindsError> {
    engine()?.get(T::ID).ok_or_else(|| {
        EngineKindsError(format!("{} is not listed in register_engine_kinds", T::ID))
    })
}

/// Load a typed engine document at its current version: validate and deserialize it.
pub fn load<T: EngineKind>(value: Value, context: &KindContext<'_>) -> Result<T, KindError> {
    let kind = engine_kind::<T>().map_err(|error| KindError {
        kind: T::ID.to_owned(),
        problems: vec![Problem {
            pointer: String::new(),
            message: ErrorChain(&error).to_string(),
        }],
    })?;
    let value = kind.load(value, context)?;
    serde_json::from_value(value).map_err(|error| kind.problem("", ErrorChain(&error).to_string()))
}

#[cfg(test)]
mod header_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod tests;

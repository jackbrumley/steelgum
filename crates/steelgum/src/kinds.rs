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
//! Tools, the editor and running games all load a kind through
//! [`Kind::load`], so a document is upgraded and checked the same way
//! wherever it is read. `steelgum.json` lists a project's documents by kind
//! under `data_documents`; a kind with a [`Location::Fixed`] path, such as
//! `materials.json`, needs no entry.
//!
//! Registration stores each kind type-erased, so the registry does not depend
//! on where a kind comes from. Games will later declare their own kinds in
//! their runner declaration as a schema without a Rust type; those join the
//! registry for one project, under the game's own ID namespace.

use std::path::Path;
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

pub use crate::json_schema::Problem;
pub use crate::json_schema::identity::{IdentitySite, SiteRole};

/// The ID namespace of kinds the engine defines, as in `steelgum.surface-materials`.
pub const ENGINE_NAMESPACE: &str = "steelgum";

/// A Rust type that is a registered engine document kind.
///
/// The document is a JSON object whose top-level `version` field holds
/// [`EngineKind::VERSION`]. Doc comments and `#[schemars(...)]` ranges on
/// the type become the schema an agent reads to author the document.
pub trait EngineKind: Serialize + DeserializeOwned + JsonSchema {
    /// `steelgum.NAME`, where NAME uses lowercase letters, digits, `-` and `_`.
    const ID: &'static str;
    const VERSION: u32;
    const LABEL: &'static str;
    /// What the document configures, for agents choosing a kind.
    const DESCRIPTION: &'static str;
    const LOCATION: Location;

    /// Steps that raise older shipped versions to the next one.
    fn migrations() -> Vec<Migration> {
        Vec::new()
    }

    /// Rules the schema cannot express. An empty list means the document is valid.
    fn check(&self, context: &KindContext<'_>) -> Vec<Problem>;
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
/// shape of version `from + 1`. The registry then sets `version` itself.
#[derive(Clone, Copy)]
pub struct Migration {
    pub from: u32,
    pub upgrade: fn(&mut Value, &MigrationContext<'_>) -> Result<(), String>,
}

/// What a migration step may consult besides the document.
///
/// The identity migration in `docs/identity.md` adds the project UUID and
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

/// A document that passed every check, at the kind's current version.
#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    pub value: Value,
    /// The version the document was stored in, when a migration raised it.
    pub migrated_from: Option<u32>,
}

type Checker = dyn Fn(Value, &KindContext<'_>) -> Vec<Problem> + Send + Sync;

/// A registered kind, independent of the Rust type that defined it.
pub struct Kind {
    id: String,
    version: u32,
    label: String,
    description: String,
    location: Location,
    schema: Value,
    migrations: Vec<Migration>,
    check: Box<Checker>,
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

    /// Raise a document to the current version, without checking the result.
    pub fn upgrade(
        &self,
        mut value: Value,
        context: &MigrationContext<'_>,
    ) -> Result<Loaded, KindError> {
        let stored = match value.get("version").and_then(Value::as_u64) {
            Some(version) => u32::try_from(version).unwrap_or(u32::MAX),
            None => return Err(self.problem("/version", "needs a whole-number version")),
        };
        if stored > self.version {
            return Err(self.problem(
                "/version",
                format!(
                    "version {stored} is newer than this Steelgum reads ({}). Update Steelgum",
                    self.version
                ),
            ));
        }
        for from in stored..self.version {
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
            value["version"] = json!(from + 1);
        }
        Ok(Loaded {
            value,
            migrated_from: (stored < self.version).then_some(stored),
        })
    }

    /// Upgrade a document, then check it against the schema and the kind's rules.
    pub fn load(&self, value: Value, context: &KindContext<'_>) -> Result<Loaded, KindError> {
        let loaded = self.upgrade(value, &context.migration())?;
        crate::json_schema::validate(&self.schema, &loaded.value).map_err(|problems| {
            KindError {
                kind: self.id.clone(),
                problems,
            }
        })?;
        let problems = (self.check)(loaded.value.clone(), context);
        if !problems.is_empty() {
            return Err(KindError {
                kind: self.id.clone(),
                problems,
            });
        }
        Ok(loaded)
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
                .map_err(|error| format!("kind {id:?} path {path:?}: {error}"))?;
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
        let mut schema = schemars::schema_for!(T).to_value();
        let version = schema
            .pointer_mut("/properties/version")
            .ok_or_else(|| format!("kind {id:?} needs a top-level version field"))?;
        *version = json!({
            "const": T::VERSION,
            "description": "The kind's document version. Older versions are upgraded on load and on the next edit.",
        });
        crate::json_schema::check_schema(&schema).map_err(|error| {
            format!("kind {id:?} derives a schema Steelgum cannot check: {error}")
        })?;
        self.kinds.push(Kind {
            id: id.to_owned(),
            version: T::VERSION,
            label: T::LABEL.to_owned(),
            description: T::DESCRIPTION.to_owned(),
            location: T::LOCATION,
            schema,
            migrations,
            check: Box::new(|value, context| match serde_json::from_value::<T>(value) {
                Ok(document) => document.check(context),
                Err(error) => vec![Problem {
                    pointer: String::new(),
                    message: error.to_string(),
                }],
            }),
        });
        Ok(())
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

/// Every engine kind. A new engine system adds its type here.
fn register_engine_kinds(registry: &mut KindRegistry) -> Result<(), String> {
    registry.register::<crate::materials::MaterialLibrary>()?;
    registry.register::<crate::look::AssetLook>()?;
    Ok(())
}

/// The engine's kinds, registered once.
pub fn engine() -> &'static KindRegistry {
    static ENGINE: OnceLock<KindRegistry> = OnceLock::new();
    ENGINE.get_or_init(|| {
        let mut registry = KindRegistry::default();
        // Engine kinds are fixed at compile time and `kinds::tests` registers
        // them, so a failure here is a defect caught by the test suite.
        register_engine_kinds(&mut registry).expect("engine document kinds register cleanly");
        registry
    })
}

/// The engine kind a type registered, for typed loading.
pub fn engine_kind<T: EngineKind>() -> &'static Kind {
    engine()
        .get(T::ID)
        .expect("every EngineKind is listed in register_engine_kinds")
}

/// Load a typed engine document: upgrade, validate and deserialize it.
pub fn load<T: EngineKind>(value: Value, context: &KindContext<'_>) -> Result<T, KindError> {
    let kind = engine_kind::<T>();
    let loaded = kind.load(value, context)?;
    serde_json::from_value(loaded.value).map_err(|error| kind.problem("", error.to_string()))
}

#[cfg(test)]
mod tests;

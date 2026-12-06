//! The registry of kinds a project can use, and the engine's own kinds
//! registered once for every caller.

use std::path::Path;
use std::sync::OnceLock;

use serde_json::Value;

use super::{
    EngineKind, FileHeader, HeaderError, Kind, KindContext, KindError, Location, Migration,
    Problem, Scope, header,
};
use steelgum_platform::error_chain::ErrorChain;

/// The kinds a project can use.
///
/// A project's registry builds on the engine's (see
/// [`KindRegistry::project`]): lookups search the engine's kinds, then the
/// game's own.
#[derive(Default)]
pub struct KindRegistry {
    /// The engine's kinds, beneath a project's game kinds.
    pub(super) base: Option<&'static KindRegistry>,
    pub(super) kinds: Vec<Kind>,
}

impl KindRegistry {
    /// Register an engine kind, deriving its schema and checking that the
    /// schema uses only keywords Steelgum validates.
    pub fn register<T: EngineKind>(&mut self) -> Result<(), String> {
        // `KindId::new` checked the namespace and name when it was built.
        let id = T::ID.as_str();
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
        check_scope(id, T::SCOPE, T::LOCATION)?;
        let migrations = T::migrations();
        check_migrations(id, T::VERSION, T::SCOPE, &migrations)?;
        header::check_unheaded(id, T::VERSION, T::SCOPE, T::UNHEADED)?;
        let schema = header::header_schema(
            id,
            T::VERSION,
            T::SCOPE,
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
            layout: T::LAYOUT,
            schema,
            migrations,
            origin: super::Origin::Engine,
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
            order: Box::new(|value| {
                let document: T = serde_json::from_value(value.clone())
                    .map_err(|error| ErrorChain(&error).to_string())?;
                crate::json_text::Node::from_serialize(&document)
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
        self.iter().find(|kind| kind.id == id)
    }

    /// The kind that owns a fixed project path, such as `materials.json`.
    pub fn fixed(&self, path: &Path) -> Option<&Kind> {
        self.iter().find(
            |kind| matches!(kind.location, Location::Fixed(fixed) if Path::new(fixed) == path),
        )
    }

    /// The kind whose name patterns match a project path, such as a
    /// preview model's `**/previews/*.json`.
    pub fn patterned(&self, path: &Path) -> Option<&Kind> {
        self.iter().find(|kind| match kind.location {
            Location::Patterns(patterns) => patterns
                .iter()
                .any(|pattern| super::pattern::matches(pattern, path)),
            _ => false,
        })
    }

    /// Every kind: the engine's first, then the game's.
    pub fn iter(&self) -> impl Iterator<Item = &Kind> {
        let base = self.base.into_iter().flat_map(|base| base.kinds.iter());
        base.chain(self.kinds.iter())
    }
}

/// An exchange kind travels between programs and nothing else does.
fn check_scope(id: &str, scope: Scope, location: Location) -> Result<(), String> {
    let exchanged = matches!(location, Location::Exchange(_));
    if exchanged != (scope == Scope::Exchange) {
        return Err(format!(
            "kind {id:?}: Scope::Exchange and Location::Exchange go together"
        ));
    }
    Ok(())
}

/// The migration steps form one contiguous chain from version 1. An
/// exchange kind has none: only its current version exists.
fn check_migrations(
    id: &str,
    version: u32,
    scope: Scope,
    migrations: &[Migration],
) -> Result<(), String> {
    if scope == Scope::Exchange {
        if migrations.is_empty() {
            return Ok(());
        }
        return Err(format!(
            "exchange kind {id:?} has migrations; only its current version exists"
        ));
    }
    for migration in migrations {
        let repeated = migrations
            .iter()
            .filter(|other| other.from == migration.from)
            .count()
            > 1;
        if migration.from >= version || repeated {
            return Err(format!(
                "kind {id:?} has a repeated or future migration from version {}",
                migration.from
            ));
        }
    }
    // The chain is contiguous: every shipped version has its step.
    if let Some(from) = (1..version).find(|from| !migrations.iter().any(|m| m.from == *from)) {
        return Err(format!(
            "kind {id:?} has no migration from version {from}; every version from 1 needs one"
        ));
    }
    Ok(())
}

/// Every engine kind. A new engine system adds its type here.
fn register_engine_kinds(registry: &mut KindRegistry) -> Result<(), String> {
    registry.register::<crate::materials::MaterialLibrary>()?;
    registry.register::<crate::look::AssetLook>()?;
    crate::playtest::register_kinds(registry)?;
    registry.register::<crate::input::PlayerBindings>()?;
    registry.register::<crate::audio::SoundBank>()?;
    registry.register::<crate::camera::CameraProfile>()?;
    registry.register::<crate::character::CharacterProfile>()?;
    registry.register::<crate::recipe::Recipe>()?;
    registry.register::<crate::recipe::exchange::Job>()?;
    registry.register::<crate::recipe::exchange::StepResult>()?;
    registry.register::<crate::project::ProjectManifest>()?;
    registry.register::<crate::rendering::model::PreviewModel>()?;
    registry.register::<crate::identity::files::FileIdentity>()?;
    registry.register::<crate::animation::ClipFile>()?;
    registry.register::<crate::animation::locomotion::LocomotionProfile>()?;
    registry.register::<crate::animation::retarget::RigMap>()?;
    registry.register::<crate::animation::hold::HoldProfile>()?;
    registry.register::<crate::animation::hold::HoldFrames>()?;
    registry.register::<crate::SceneDocument>()?;
    registry.register::<crate::declaration::GameDeclaration>()?;
    registry.register::<crate::capture::ShotList>()?;
    registry.register::<crate::capture::CaptureResults>()?;
    registry.register::<crate::telemetry::TelemetryPacket>()?;
    registry.register::<crate::playtest::report::PrintedReport>()?;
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
    engine()?.get(T::ID.as_str()).ok_or_else(|| {
        EngineKindsError(format!(
            "{} is not listed in register_engine_kinds",
            T::ID.as_str()
        ))
    })
}

/// Load a typed engine document at its current version: validate and deserialize it.
pub fn load<T: EngineKind>(value: Value, context: &KindContext<'_>) -> Result<T, KindError> {
    let kind = typed_kind::<T>()?;
    let value = kind.load(value, context)?;
    serde_json::from_value(value).map_err(|error| kind.problem("", ErrorChain(&error).to_string()))
}

/// Read a typed engine exchange document from JSON text another Steelgum
/// program wrote (see [`Kind::read_exchange`]).
pub fn read_exchange<T: EngineKind>(text: &[u8]) -> Result<T, KindError> {
    typed_kind::<T>()?.read_exchange_text(text)
}

fn typed_kind<T: EngineKind>() -> Result<&'static Kind, KindError> {
    engine_kind::<T>().map_err(|error| KindError {
        kind: T::ID.as_str().to_owned(),
        problems: vec![Problem {
            pointer: String::new(),
            message: ErrorChain(&error).to_string(),
        }],
    })
}

//! The editor's own file kinds: the per-user desktop settings, recent
//! projects, sidebar layout, review flags and agent activity log, and the
//! exchange files the editor passes to its own render processes.
//!
//! They are registered kinds like the engine's, with a header, schema
//! snapshots and an example in `schemas/`, but their Rust types live in
//! this app, so this registry holds them.
//! `steelgum::kinds::history::EDITOR_KINDS` names them for the engine's
//! check of the `schemas/` folder. Owners load per-user files through
//! `steelgum::kinds::per_user::load`, which upgrades an older file and
//! writes it back, and exchange files through `Kind::read_exchange_text`.

use std::sync::OnceLock;

use anyhow::{Context as _, Result, anyhow};
use steelgum::kinds::{EngineKind, Kind, KindRegistry};

/// Every editor kind. A new file kind of the editor adds its type here and
/// its ID to `EDITOR_KINDS`.
fn register(registry: &mut KindRegistry) -> Result<(), String> {
    registry.register::<crate::agent_activity::ActivityLog>()?;
    registry.register::<crate::settings::SettingsFile>()?;
    registry.register::<crate::editor::recent::ProjectHistory>()?;
    registry.register::<crate::editor::layout::LayoutFile>()?;
    registry.register::<crate::review_flags::Store>()?;
    registry.register::<crate::studio::request::Job>()?;
    registry.register::<crate::studio::Outcome>()?;
    registry.register::<crate::studio::animation::Job>()
}

fn registry() -> Result<&'static KindRegistry> {
    static REGISTRY: OnceLock<Result<KindRegistry, String>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| {
            let mut registry = KindRegistry::default();
            register(&mut registry)?;
            Ok(registry)
        })
        .as_ref()
        .map_err(|message| anyhow!("Steelgum's editor kinds are invalid: {message}"))
}

/// The registered kind of an editor file type.
pub(crate) fn kind<T: EngineKind>() -> Result<&'static Kind> {
    registry()?.get(T::ID.as_str()).with_context(|| {
        format!(
            "{} is not registered among the editor kinds",
            T::ID.as_str()
        )
    })
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use steelgum::kinds::history;

    use super::*;

    fn repository_schemas() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(history::SCHEMAS_FOLDER)
    }

    #[test]
    fn every_editor_kind_matches_its_committed_history() {
        let schemas = repository_schemas();
        let write =
            std::env::var(history::WRITE_SNAPSHOTS_VARIABLE).is_ok_and(|value| value == "1");
        let mut problems = Vec::new();
        for kind in registry().unwrap().iter() {
            if write {
                let schemas = schemas.canonicalize().unwrap();
                history::write_missing_snapshot(kind, &schemas).unwrap();
            }
            problems.extend(history::check(kind, &schemas));
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn the_engine_lists_exactly_the_editor_kinds() {
        let mut registered: Vec<&str> = registry().unwrap().iter().map(Kind::id).collect();
        registered.sort_unstable();
        assert_eq!(registered, history::EDITOR_KINDS);
    }
}

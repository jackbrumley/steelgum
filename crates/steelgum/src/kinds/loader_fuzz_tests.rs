//! Property tests of every registered kind's loader: arbitrary JSON,
//! mutated examples and damaged file text never panic a loader, and every
//! refusal is a typed error that names the kind and the value at fault.
//!
//! The kinds come from the engine registry, so a new kind is covered the
//! day it registers.

use std::path::Path;

use proptest::prelude::*;
use serde_json::{Value, json};

use super::*;
use crate::fuzz::{self, Damage, Mutation};

fn kinds() -> Vec<&'static Kind> {
    engine()
        .expect("the engine kinds register")
        .iter()
        .collect()
}

fn project_root() -> &'static Path {
    static ROOT: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| tempfile::tempdir().expect("a temporary folder"))
        .path()
}

/// Load `value` as a document of `kind` at a path where the kind keeps its
/// files, since a kind's rules may read the document's path.
fn load(kind: &Kind, value: Value, named_files: NamedFiles) -> Result<Value, KindError> {
    let document = history::example_document(kind.location());
    let context = KindContext {
        root: project_root(),
        document: &document,
        named_files,
    };
    kind.load(value, &context)
}

/// A refusal names its kind and at least one problem, each with a message
/// and a JSON Pointer.
fn typed<T>(kind: &Kind, result: &Result<T, KindError>) -> Result<(), TestCaseError> {
    if let Err(error) = result {
        prop_assert_eq!(&error.kind, kind.id());
        prop_assert!(
            !error.problems.is_empty(),
            "{} refused with no problem",
            kind.id()
        );
        for problem in &error.problems {
            prop_assert!(
                !problem.message.is_empty(),
                "{}: an empty problem",
                kind.id()
            );
            prop_assert!(
                problem.pointer.is_empty() || problem.pointer.starts_with('/'),
                "{}: {:?} is not a JSON Pointer",
                kind.id(),
                problem.pointer
            );
        }
    }
    Ok(())
}

/// Every entry point that reads a document of `kind`. A document the loader
/// accepts also lists its identity sites and writes back as text.
fn exercise(kind: &Kind, value: &Value) -> Result<(), TestCaseError> {
    typed(kind, &kind.stored_version(value))?;
    typed(kind, &kind.require_current(value))?;
    typed(
        kind,
        &kind.upgrade(value.clone(), &fuzz::migration_context()),
    )?;
    for named_files in [NamedFiles::Skip, NamedFiles::Check] {
        let loaded = load(kind, value.clone(), named_files);
        typed(kind, &loaded)?;
        if let Ok(loaded) = loaded {
            prop_assert_eq!(&loaded, value, "loading never changes a document");
            kind.identity_sites(&loaded);
            let text = serde_json::to_string_pretty(&loaded).expect("a value serializes");
            typed(kind, &kind.write_text(&text, &loaded))?;
        }
    }
    if kind.scope() == Scope::PerUser {
        let document = history::example_document(kind.location());
        let context = KindContext {
            root: project_root(),
            document: &document,
            named_files: NamedFiles::Skip,
        };
        let upgraded = kind.upgrade_per_user(value.clone(), &context, None);
        typed(kind, &upgraded)?;
    }
    if kind.scope() == Scope::Exchange {
        typed(kind, &kind.read_exchange::<Value>(value.clone()))?;
    }
    Ok(())
}

/// The loaders that read bytes, given the text of any kind's file.
fn exercise_bytes(bytes: &[u8]) {
    let shown = |error: &dyn std::error::Error| assert!(!error.to_string().is_empty());
    if let Err(error) = crate::project::ProjectManifest::parse(Path::new("steelgum.json"), bytes) {
        shown(&error);
    }
    if let Err(error) = crate::rendering::model::StaticModel::parse(bytes) {
        shown(&error);
    }
    if let Err(error) = crate::animation::ClipFile::parse(bytes) {
        shown(&error);
    }
    if let Ok(text) = std::str::from_utf8(bytes)
        && let Err(error) = crate::Scene::from_json(text)
    {
        shown(&error);
    }
}

/// The typed loaders the game uses and the kind checks validation runs
/// accept exactly the same file text.
fn loaders_agree(bytes: &[u8]) -> Result<(), TestCaseError> {
    let through_kind = |id: &str| {
        let kind = engine().expect("the engine kinds register").get(id);
        let kind = kind.expect("the kind is registered");
        crate::json_text::parse_value(bytes)
            .is_ok_and(|value| load(kind, value, NamedFiles::Skip).is_ok())
    };
    if let Ok(text) = std::str::from_utf8(bytes) {
        let scene = crate::Scene::from_json(text);
        prop_assert_eq!(
            scene.is_ok(),
            through_kind("steelgum.scene"),
            "the scene loader says {:?}",
            scene.err().map(|error| error.to_string())
        );
    }
    let manifest = crate::project::ProjectManifest::parse(Path::new("steelgum.json"), bytes);
    prop_assert_eq!(
        manifest.is_ok(),
        through_kind("steelgum.project"),
        "the manifest loader says {:?}",
        manifest.err().map(|error| error.to_string())
    );
    Ok(())
}

fn example(kind: &Kind) -> Value {
    let text = fuzz::history_text(kind.id(), history::EXAMPLE_FILE);
    serde_json::from_str(&text).expect("every example is JSON")
}

proptest! {
    #![proptest_config(fuzz::config(128))]

    #[test]
    fn arbitrary_values_never_panic_a_loader(value in fuzz::json_value(6)) {
        for kind in kinds() {
            exercise(kind, &value)?;
        }
    }

    #[test]
    fn mutated_examples_never_panic_a_loader(
        pick in any::<prop::sample::Index>(),
        mutations in prop::collection::vec(fuzz::mutation(), 1..4),
    ) {
        let kinds = kinds();
        let kind = kinds[pick.index(kinds.len())];
        let value = fuzz::mutate(example(kind), &mutations);
        for other in &kinds {
            exercise(other, &value)?;
        }
        let text = serde_json::to_vec_pretty(&value).expect("a value serializes");
        loaders_agree(&text)?;
    }

    /// Small changes that keep each value's JSON type, so many results are
    /// still valid and reach the deeper rules of the scene and manifest.
    #[test]
    fn the_loaders_agree_on_tweaked_scenes_and_manifests(
        manifest in any::<bool>(),
        tweaks in prop::collection::vec(fuzz::tweak(), 1..6),
    ) {
        let id = if manifest { "steelgum.project" } else { "steelgum.scene" };
        let kind = engine().expect("the engine kinds register").get(id).expect("registered");
        let value = fuzz::mutate(example(kind), &tweaks);
        exercise(kind, &value)?;
        loaders_agree(&serde_json::to_vec_pretty(&value).expect("a value serializes"))?;
    }

    #[test]
    fn damaged_files_never_panic_a_loader(
        pick in any::<prop::sample::Index>(),
        damage in fuzz::damage(),
    ) {
        let kinds = kinds();
        let kind = kinds[pick.index(kinds.len())];
        let bytes = fuzz::damaged(&fuzz::history_text(kind.id(), history::EXAMPLE_FILE), &damage);
        exercise_bytes(&bytes);
        loaders_agree(&bytes)?;
        if let Ok(value) = crate::json_text::parse_value(&bytes) {
            exercise(kind, &value)?;
        }
    }

    #[test]
    fn a_header_reads_exactly_when_both_fields_are_well_formed(
        kind_field in prop::option::of(fuzz::json_value(1)),
        version_field in prop::option::of(fuzz::json_value(1)),
        extra in fuzz::json_value(2),
    ) {
        let mut document = match extra {
            Value::Object(object) => object,
            _ => serde_json::Map::new(),
        };
        document.remove(header::KIND_FIELD);
        document.remove(header::VERSION_FIELD);
        if let Some(kind) = &kind_field {
            document.insert(header::KIND_FIELD.into(), kind.clone());
        }
        if let Some(version) = &version_field {
            document.insert(header::VERSION_FIELD.into(), version.clone());
        }
        let value = Value::Object(document);
        let well_formed_version = version_field
            .as_ref()
            .and_then(Value::as_u64)
            .is_some_and(|version| (1..=u64::from(u32::MAX)).contains(&version));
        let read = FileHeader::read(&value);
        match (&kind_field, read) {
            (Some(Value::String(kind)), Ok(header)) => {
                prop_assert!(well_formed_version);
                prop_assert_eq!(&header.kind, kind);
            }
            (_, Ok(header)) => prop_assert!(false, "read {:?} without a string kind", header),
            (Some(Value::String(_)), Err(_)) => prop_assert!(!well_formed_version),
            (_, Err(_)) => {}
        }
        let identified = engine().expect("the engine kinds register").identify(&value);
        if let Ok(kind) = identified {
            prop_assert_eq!(Some(json!(kind.id())), kind_field);
        }
        for kind in kinds() {
            exercise(kind, &value)?;
        }
    }
}

#[test]
fn deep_nesting_is_refused_without_overflowing_the_stack() {
    let scene = fuzz::history_text("steelgum.scene", history::EXAMPLE_FILE);
    let bytes = fuzz::damaged(&scene, &Damage::Nest(10_000));
    exercise_bytes(&bytes);
    let mut value = example(engine_kind::<crate::SceneDocument>().expect("scenes register"));
    value = fuzz::mutate(value, &[Mutation::Nest(1, 120)]);
    for kind in kinds() {
        exercise(kind, &value).expect("a deep document is refused");
    }
}

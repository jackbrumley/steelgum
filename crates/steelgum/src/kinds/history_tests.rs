//! Every registered kind against its committed history in `schemas/`, and
//! the history check itself on a kind made for the test.

use crate::kinds::{KindId, TextLayout};
use std::fs;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::history::{self, EXAMPLE_FILE, WRITE_SNAPSHOTS_VARIABLE};
use super::*;

/// Kinds whose current version still predates the file header. Each one
/// leaves this list in the format step that gives it the header, and the
/// list only shrinks. Surface materials left it at version 2 (step F3).
const NOT_YET_HEADED: &[&str] = &[];

fn repository_schemas() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(history::SCHEMAS_FOLDER)
}

#[test]
fn every_engine_kind_matches_its_committed_history() {
    let schemas = repository_schemas();
    if std::env::var(WRITE_SNAPSHOTS_VARIABLE).is_ok_and(|value| value == "1") {
        let schemas = schemas
            .canonicalize()
            .expect("the repository has a schemas folder");
        for kind in engine().unwrap().iter() {
            history::write_missing_snapshot(kind, &schemas).expect("the snapshot is written");
        }
    }
    let problems: Vec<String> = engine()
        .unwrap()
        .iter()
        .flat_map(|kind| history::check(kind, &schemas))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_schemas_folder_is_a_registered_kind() {
    let entries = fs::read_dir(repository_schemas()).expect("the schemas folder is readable");
    for entry in entries {
        let name = entry.expect("a folder entry").file_name();
        let name = name.to_string_lossy();
        let outside = history::EDITOR_KINDS
            .iter()
            .chain(history::SCRIPT_KINDS)
            .any(|kind| *kind == name);
        assert!(
            engine().unwrap().get(&name).is_some() || outside,
            "schemas/{name} is not a registered kind"
        );
    }
}

#[test]
fn every_script_kind_has_a_consistent_history() {
    let problems: Vec<String> = history::SCRIPT_KINDS
        .iter()
        .flat_map(|kind| history::check_files(&repository_schemas(), kind))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn only_listed_kinds_lack_the_header_at_their_current_version() {
    let unheaded: Vec<&str> = engine()
        .unwrap()
        .iter()
        .filter(|kind| !kind.unheaded().is_headed(kind.version()))
        .map(Kind::id)
        .collect();
    assert_eq!(unheaded, NOT_YET_HEADED);
}

/// Version 2 renamed `size` to `width`. Version 1 stored only `version`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Panel {
    kind: String,
    version: u32,
    width: f32,
}

impl EngineKind for Panel {
    const ID: KindId = KindId::new("steelgum.test-panel");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Test panel";
    const DESCRIPTION: &'static str = "A kind for history tests.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: |value, _| {
                let object = value.as_object_mut().ok_or("expected an object")?;
                let size = object.remove("size").ok_or("missing size")?;
                object.insert("width".into(), size);
                Ok(())
            },
        }]
    }

    /// A rule the schema does not state, for the example check.
    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        if self.width > 0. {
            return Vec::new();
        }
        vec![Problem {
            pointer: "/width".into(),
            message: "a panel needs a positive width".into(),
        }]
    }

    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

const VERSION_ONE: &str = r#"{"type": "object", "additionalProperties": false,
    "properties": {"version": {"const": 1}, "size": {"type": "number"}},
    "required": ["version", "size"]}"#;

/// A complete history of the panel kind in a temporary folder.
fn panel_history() -> (tempfile::TempDir, KindRegistry) {
    let mut registry = KindRegistry::default();
    registry.register::<Panel>().unwrap();
    let kind = registry.get(Panel::ID.as_str()).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let schemas = folder.path().canonicalize().unwrap();
    assert!(history::write_missing_snapshot(kind, &schemas).unwrap());
    assert!(
        !history::write_missing_snapshot(kind, &schemas).unwrap(),
        "an existing snapshot is never replaced"
    );
    let write = |path: PathBuf, value: &Value| fs::write(path, value.to_string()).unwrap();
    let panel = history::kind_folder(&schemas, Panel::ID.as_str());
    fs::write(
        history::snapshot_path(&schemas, Panel::ID.as_str(), 1),
        VERSION_ONE,
    )
    .unwrap();
    let (before, after) = history::step_paths(&schemas, Panel::ID.as_str(), 1);
    write(before, &json!({"version": 1, "size": 2}));
    write(
        after,
        &json!({"kind": Panel::ID.as_str(), "version": 2, "width": 2}),
    );
    write(
        panel.join(EXAMPLE_FILE),
        &json!({"kind": Panel::ID.as_str(), "version": 2, "width": 3}),
    );
    (folder, registry)
}

fn problems(folder: &Path, registry: &KindRegistry) -> Vec<String> {
    history::check(registry.get(Panel::ID.as_str()).unwrap(), folder)
}

#[test]
fn a_complete_history_passes() {
    let (folder, registry) = panel_history();
    assert_eq!(problems(folder.path(), &registry), Vec::<String>::new());
}

#[test]
fn a_changed_schema_without_a_new_version_fails() {
    let (folder, registry) = panel_history();
    let path = history::snapshot_path(folder.path(), Panel::ID.as_str(), 2);
    let mut snapshot: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    snapshot["properties"]["width"]["maximum"] = json!(10);
    fs::write(&path, snapshot.to_string()).unwrap();
    let found = problems(folder.path(), &registry);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("differs from v2.json")),
        "{found:?}"
    );
}

#[test]
fn missing_snapshots_and_fixtures_fail() {
    let (folder, registry) = panel_history();
    fs::remove_file(history::snapshot_path(folder.path(), Panel::ID.as_str(), 1)).unwrap();
    fs::remove_file(history::step_paths(folder.path(), Panel::ID.as_str(), 1).1).unwrap();
    fs::remove_file(history::kind_folder(folder.path(), Panel::ID.as_str()).join(EXAMPLE_FILE))
        .unwrap();
    let found = problems(folder.path(), &registry);
    for expected in [
        "no readable snapshot of version 1",
        "step v1 to v2 needs its fixture",
        "needs example.json",
    ] {
        assert!(
            found.iter().any(|problem| problem.contains(expected)),
            "{expected}: {found:?}"
        );
    }
}

#[test]
fn a_step_that_does_not_produce_its_after_fixture_fails() {
    let (folder, registry) = panel_history();
    let (_, after) = history::step_paths(folder.path(), Panel::ID.as_str(), 1);
    fs::write(
        after,
        json!({"kind": Panel::ID.as_str(), "version": 2, "width": 5}).to_string(),
    )
    .unwrap();
    let found = problems(folder.path(), &registry);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("does not produce the after fixture")),
        "{found:?}"
    );
}

#[test]
fn fixtures_must_match_the_schema_of_their_version() {
    let (folder, registry) = panel_history();
    let (before, _) = history::step_paths(folder.path(), Panel::ID.as_str(), 1);
    fs::write(
        before,
        json!({"version": 1, "size": 2, "colour": "red"}).to_string(),
    )
    .unwrap();
    let found = problems(folder.path(), &registry);
    assert!(
        found
            .iter()
            .any(|problem| problem
                .contains("the before fixture does not match its version's schema")),
        "{found:?}"
    );
}

/// Found by the kind loader property tests: the scene example matched its
/// schema but broke the scene rules, because only the schema was checked.
#[test]
fn an_example_must_keep_the_kinds_rules() {
    let (folder, registry) = panel_history();
    fs::write(
        history::kind_folder(folder.path(), Panel::ID.as_str()).join(EXAMPLE_FILE),
        json!({"kind": Panel::ID.as_str(), "version": 2, "width": -3}).to_string(),
    )
    .unwrap();
    let found = problems(folder.path(), &registry);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("a panel needs a positive width")),
        "{found:?}"
    );
}

#[test]
fn a_snapshot_beyond_the_current_version_fails() {
    let (folder, registry) = panel_history();
    fs::write(
        history::snapshot_path(folder.path(), Panel::ID.as_str(), 3),
        VERSION_ONE,
    )
    .unwrap();
    let found = problems(folder.path(), &registry);
    assert!(
        found
            .iter()
            .any(|problem| problem.contains("v3.json exists")),
        "{found:?}"
    );
}

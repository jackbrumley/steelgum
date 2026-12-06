use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::kinds::{KindContext, NamedFiles};

fn game(value: Value) -> ProjectGame {
    serde_json::from_value(value).unwrap()
}

/// The schema of `test.loot` version 1, with the header as Steelgum writes it.
fn loot_schema() -> Value {
    json!({
        "title": "Loot table",
        "description": "What a crate drops.",
        "type": "object",
        "required": ["kind", "version", "drops"],
        "additionalProperties": false,
        "properties": {
            "kind": {"const": "test.loot", "description": "The document kind. Every Steelgum file names its kind."},
            "version": {"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."},
            "drops": {"type": "array", "items": {"type": "string"}}
        }
    })
}

fn project_with(schema: &Value) -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("schemas/test.loot/v1.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(schema).unwrap()).unwrap();
    folder
}

fn loot_game() -> ProjectGame {
    game(json!({"id": "test", "kinds": [{"id": "test.loot", "version": 1}]}))
}

fn registration_error(root: &Path) -> String {
    match KindRegistry::project(root, Some(&loot_game())) {
        Ok(_) => panic!("the game kind registered"),
        Err(error) => ErrorChain(&error).to_string(),
    }
}

#[test]
fn a_declaration_keeps_to_the_games_namespace() {
    for (bad, fragment) in [
        (json!({"id": "steelgum"}), "reserved for the engine's kinds"),
        (json!({"id": "Ground Sector"}), "lowercase letters"),
        (
            json!({"id": "test", "kinds": [{"id": "steelgum.loot", "version": 1}]}),
            "the steelgum namespace is reserved for the engine. Name it test.NAME",
        ),
        (
            json!({"id": "test", "kinds": [{"id": "other.loot", "version": 1}]}),
            "must be test.NAME",
        ),
        (
            json!({"id": "test", "kinds": [{"id": "test.", "version": 1}]}),
            "must be test.NAME",
        ),
        (
            json!({"id": "test", "kinds": [{"id": "test.loot", "version": 1}, {"id": "test.loot", "version": 1}]}),
            "declared twice",
        ),
        (
            json!({"id": "test", "kinds": [{"id": "test.loot", "version": 2}]}),
            "data-only migrations",
        ),
    ] {
        let error = validate(&game(bad.clone())).unwrap_err();
        assert!(error.contains(fragment), "{bad}: {error}");
    }
    validate(&loot_game()).unwrap();
}

#[test]
fn a_game_kind_joins_the_engines_kinds_from_its_schema() {
    let folder = project_with(&loot_schema());
    let registry = KindRegistry::project(folder.path(), Some(&loot_game())).unwrap();
    let kind = registry.get("test.loot").unwrap();
    assert_eq!(kind.label(), "Loot table");
    assert_eq!(kind.origin(), Origin::Game);
    assert_eq!(kind.location(), Location::Declared);
    assert_eq!(kind.schema(), &loot_schema());
    assert!(registry.get("steelgum.sound-bank").is_some());
    assert_eq!(
        registry.iter().last().map(Kind::id),
        Some("test.loot"),
        "the engine's kinds come first"
    );

    let context = KindContext {
        root: folder.path(),
        document: Path::new("loot.json"),
        named_files: NamedFiles::Check,
    };
    let good = json!({"kind": "test.loot", "version": 1, "drops": ["ammo"]});
    kind.load(good, &context).unwrap();
    let wrong = kind
        .load(
            json!({"kind": "test.loot", "version": 1, "drops": [3]}),
            &context,
        )
        .unwrap_err();
    assert_eq!(wrong.problems[0].pointer, "/drops/0");
    let bare = kind.load(json!({"drops": []}), &context).unwrap_err();
    assert_eq!(
        bare.problems[0].message,
        "needs the header \"kind\": \"test.loot\", \"version\": 1 as its first fields. Add both to the file"
    );
    let newer = kind
        .load(
            json!({"kind": "test.loot", "version": 2, "drops": []}),
            &context,
        )
        .unwrap_err();
    assert!(newer.problems[0].message.contains("newer"), "{newer}");
}

#[test]
fn a_game_kind_needs_a_readable_schema_that_states_the_header() {
    let empty = tempfile::tempdir().unwrap();
    let error = registration_error(empty.path());
    assert!(
        error.contains("could not read its schema schemas/test.loot/v1.json")
            && error.contains("Game kinds"),
        "{error}"
    );

    let mut loose = loot_schema();
    loose["properties"]["version"] = json!({"type": "integer"});
    let error = registration_error(project_with(&loose).path());
    assert!(
        error.contains("must state the header as Steelgum writes it")
            && error.contains("\"const\":1"),
        "{error}"
    );

    let mut unlabelled = loot_schema();
    unlabelled.as_object_mut().unwrap().remove("title");
    let error = registration_error(project_with(&unlabelled).path());
    assert!(
        error.contains("needs a top-level \"title\" string"),
        "{error}"
    );

    let mut unknown = loot_schema();
    unknown["properties"]["drops"]["patternProperties"] = json!({});
    let error = registration_error(project_with(&unknown).path());
    assert!(error.contains("game kind test.loot"), "{error}");
}

#[test]
fn a_game_kinds_history_needs_its_example() {
    let folder = project_with(&loot_schema());
    let registry = KindRegistry::project(folder.path(), Some(&loot_game())).unwrap();
    let kind = registry.get("test.loot").unwrap();
    let schemas = folder.path().join(SCHEMAS_FOLDER);
    let problems = super::super::history::check(kind, &schemas);
    assert!(
        problems.len() == 1 && problems[0].contains("test.loot needs example.json"),
        "{problems:?}"
    );
    std::fs::write(
        schemas.join("test.loot/example.json"),
        r#"{"kind": "test.loot", "version": 1, "drops": ["ammo"]}"#,
    )
    .unwrap();
    assert_eq!(
        super::super::history::check(kind, &schemas),
        Vec::<String>::new()
    );
}

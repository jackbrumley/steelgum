//! Exchange kinds: headed from version 1, no migrations, and only the
//! current version is read.

use crate::kinds::KindId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::header::{BUILD_VERSION, EXCHANGE_COMMENT};
use super::*;

/// An exchange kind at version 2: version 1 existed, but nothing keeps it.
#[derive(Debug, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct Packet {
    kind: String,
    version: u32,
    tick: u32,
}

impl EngineKind for Packet {
    const ID: KindId = KindId::new("steelgum.test-packet");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Test packet";
    const DESCRIPTION: &'static str = "An exchange kind for registry tests.";
    const LOCATION: Location = Location::Exchange("a test pipe");
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Compact;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

fn packet_kind(registry: &mut KindRegistry) -> &Kind {
    registry.register::<Packet>().unwrap();
    registry.get(Packet::ID.as_str()).unwrap()
}

#[test]
fn an_exchange_kind_reads_only_its_current_version() {
    let mut registry = KindRegistry::default();
    let kind = packet_kind(&mut registry);
    let read = |value| kind.read_exchange::<Packet>(value);
    assert_eq!(
        read(json!({"kind": Packet::ID.as_str(), "version": 2, "tick": 4})).unwrap(),
        Packet {
            kind: Packet::ID.as_str().into(),
            version: 2,
            tick: 4
        }
    );
    for (value, found) in [
        (
            json!({"kind": Packet::ID.as_str(), "version": 1, "tick": 4}),
            Some(1),
        ),
        (
            json!({"kind": Packet::ID.as_str(), "version": 3, "tick": 4}),
            Some(3),
        ),
        (json!({"version": 1, "tick": 4}), None),
        (json!({"tick": 4}), None),
    ] {
        let error = read(value).unwrap_err();
        let expected = HeaderError::OtherBuild {
            kind: Packet::ID.as_str().into(),
            found,
            current: 2,
        };
        assert_eq!(error.problems, vec![expected.problem()]);
        let message = error.to_string();
        assert!(
            message.contains("rebuild") || message.contains("Rebuild"),
            "{message}"
        );
        assert!(message.contains(BUILD_VERSION), "{message}");
        assert!(!message.contains(UPGRADE_COMMAND), "{message}");
    }
    let wrong = read(json!({"kind": "steelgum.other", "version": 2, "tick": 4})).unwrap_err();
    assert_eq!(wrong.problems[0].pointer, "/kind");
    let invalid = read(json!({"kind": Packet::ID.as_str(), "version": 2, "tick": -1})).unwrap_err();
    assert_eq!(invalid.problems[0].pointer, "/tick");
}

#[test]
fn an_exchange_schema_says_so() {
    let mut registry = KindRegistry::default();
    let kind = packet_kind(&mut registry);
    assert_eq!(kind.schema()["$comment"], json!(EXCHANGE_COMMENT));
    assert_eq!(
        kind.summary()["location"],
        json!({"exchange": "a test pipe"})
    );
}

#[test]
fn only_exchange_kinds_are_read_as_exchange() {
    let registry = engine().unwrap();
    let materials = registry.get("steelgum.surface-materials").unwrap();
    let error = materials
        .read_exchange::<serde_json::Value>(json!({"kind": materials.id(), "version": 2}))
        .unwrap_err();
    assert!(
        error.to_string().contains("not an exchange kind"),
        "{error}"
    );
}

macro_rules! exchange_variant {
    ($name:ident, $location:expr, $scope:expr, $unheaded:expr, $migrations:expr) => {
        #[derive(Serialize, Deserialize, JsonSchema)]
        struct $name {
            kind: String,
            version: u32,
        }

        impl EngineKind for $name {
            const ID: KindId = KindId::new("steelgum.test-variant");
            const VERSION: u32 = 2;
            const LABEL: &'static str = "Variant";
            const DESCRIPTION: &'static str = "A kind registration refuses.";
            const LOCATION: Location = $location;
            const SCOPE: Scope = $scope;
            const UNHEADED: Unheaded = $unheaded;
            const LAYOUT: TextLayout = TextLayout::Indented;

            fn migrations() -> Vec<Migration> {
                $migrations
            }

            fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
                Vec::new()
            }

            fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
                Vec::new()
            }
        }
    };
}

fn no_step(_: &mut serde_json::Value, _: &MigrationContext<'_>) -> Result<(), String> {
    Ok(())
}

exchange_variant!(
    Unheaded1,
    Location::Exchange("a pipe"),
    Scope::Exchange,
    Unheaded::VersionOnly { through: 1 },
    Vec::new()
);
exchange_variant!(
    Migrated,
    Location::Exchange("a pipe"),
    Scope::Exchange,
    Unheaded::None,
    vec![Migration {
        from: 1,
        upgrade: no_step
    }]
);
exchange_variant!(
    Stored,
    Location::Declared,
    Scope::Exchange,
    Unheaded::None,
    Vec::new()
);
exchange_variant!(
    Kept,
    Location::Exchange("a pipe"),
    Scope::Authored,
    Unheaded::None,
    vec![Migration {
        from: 1,
        upgrade: no_step
    }]
);

#[test]
fn registration_holds_exchange_kinds_to_their_rules() {
    let refused = [
        KindRegistry::default().register::<Unheaded1>(),
        KindRegistry::default().register::<Migrated>(),
        KindRegistry::default().register::<Stored>(),
        KindRegistry::default().register::<Kept>(),
    ];
    for (result, expected) in refused.into_iter().zip([
        "from version 1",
        "has migrations",
        "go together",
        "go together",
    ]) {
        let message = result.unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn an_exchange_history_holds_only_the_current_snapshot_and_example() {
    let mut registry = KindRegistry::default();
    let kind = packet_kind(&mut registry);
    let folder = tempfile::tempdir().unwrap();
    let schemas = folder.path().canonicalize().unwrap();
    assert!(history::write_missing_snapshot(kind, &schemas).unwrap());
    let packet = history::kind_folder(&schemas, Packet::ID.as_str());
    let example = json!({"kind": Packet::ID.as_str(), "version": 2, "tick": 1});
    std::fs::write(packet.join(history::EXAMPLE_FILE), example.to_string()).unwrap();
    assert_eq!(history::check(kind, &schemas), Vec::<String>::new());
    std::fs::write(
        history::snapshot_path(&schemas, Packet::ID.as_str(), 1),
        "{}",
    )
    .unwrap();
    let problems = history::check(kind, &schemas);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("not v1.json"), "{}", problems[0]);
}

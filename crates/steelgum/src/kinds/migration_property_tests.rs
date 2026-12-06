//! Property tests of every registered kind's migration chain, on documents
//! generated from its committed fixtures. That each step turns its before
//! fixture into its after fixture is `history_tests`' job; these check
//! what holds for every document:
//!
//! - upgrading a current document changes nothing, and upgrading twice
//!   gives what upgrading once gave;
//! - an older document valid at its version either fails with a typed
//!   error, or becomes a document of the current version that matches the
//!   current schema;
//! - every UUID a migration adds is derived (UUIDv5), never minted, so two
//!   runs and two branches give the same UUIDs.

use std::collections::BTreeSet;

use proptest::prelude::*;
use serde_json::Value;

use super::*;
use crate::fuzz::{self, Mutation};

/// Every migration step of every engine kind, as the kind and the version
/// the step starts from. Exchange kinds have none: a reader accepts only
/// its own build's version.
fn steps() -> Vec<(&'static Kind, u32)> {
    let engine = engine().expect("the engine kinds register");
    engine
        .iter()
        .filter(|kind| kind.scope() != crate::kinds::Scope::Exchange)
        .flat_map(|kind| (1..kind.version()).map(move |from| (kind, from)))
        .collect()
}

fn read(kind: &Kind, file: &str) -> Value {
    serde_json::from_str(&fuzz::history_text(kind.id(), file)).expect("history files are JSON")
}

fn before_fixture(kind: &Kind, from: u32) -> Value {
    read(kind, &format!("v{from}-to-v{}.before.json", from + 1))
}

/// The schema of version `version`, as committed when it was current.
fn snapshot(kind: &Kind, version: u32) -> Value {
    read(kind, &format!("v{version}.json"))
}

/// Changes that keep a document's shape, with an occasional one that may
/// break it.
fn changes() -> impl Strategy<Value = Vec<Mutation>> {
    prop::collection::vec(prop_oneof![4 => fuzz::tweak(), 1 => fuzz::mutation()], 0..5)
}

/// Every string in a document that reads as a UUID.
fn uuids(value: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut stack = vec![value];
    while let Some(value) = stack.pop() {
        match value {
            Value::String(text) if crate::identity::Uuid::parse(text).is_ok() => {
                found.insert(text.clone());
            }
            Value::Array(items) => stack.extend(items),
            Value::Object(members) => {
                found.extend(
                    members
                        .keys()
                        .filter(|key| crate::identity::Uuid::parse(key).is_ok())
                        .cloned(),
                );
                stack.extend(members.values());
            }
            _ => {}
        }
    }
    found
}

/// The version digit of a UUID in its hyphenated form.
fn uuid_version(text: &str) -> Option<char> {
    text.chars().nth(14)
}

/// Upgrade `value` and check every property of the result.
fn check_upgrade(kind: &Kind, value: &Value) -> Result<(), TestCaseError> {
    let context = fuzz::migration_context();
    let first = kind.upgrade(value.clone(), &context);
    let again = kind.upgrade(value.clone(), &context);
    prop_assert_eq!(
        &first,
        &again,
        "{} upgrades the same document the same way twice",
        kind.id()
    );
    let upgraded = match first {
        Ok(upgraded) => upgraded,
        Err(error) => {
            prop_assert_eq!(&error.kind, kind.id());
            prop_assert!(
                !error.problems.is_empty(),
                "{} refused with no problem",
                kind.id()
            );
            return Ok(());
        }
    };
    prop_assert_eq!(
        kind.stored_version(&upgraded.value).ok(),
        Some(kind.version())
    );
    let twice = kind.upgrade(upgraded.value.clone(), &context);
    prop_assert_eq!(
        twice
            .as_ref()
            .map(|twice| (&twice.value, twice.migrated_from)),
        Ok((&upgraded.value, None)),
        "{} upgrades an upgraded document again",
        kind.id()
    );
    let before = uuids(value);
    for added in uuids(&upgraded.value).difference(&before) {
        prop_assert_eq!(
            uuid_version(added),
            Some('5'),
            "{} migration minted {} instead of deriving it",
            kind.id(),
            added
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(fuzz::config(128))]

    /// The project upgrade raises a document and then loads it: the pair
    /// never panics and refuses with a typed error.
    #[test]
    fn an_older_document_upgrades_and_loads_or_says_why(
        pick in any::<prop::sample::Index>(),
        changes in changes(),
    ) {
        let steps = steps();
        let (kind, from) = steps[pick.index(steps.len())];
        let older = fuzz::mutate(before_fixture(kind, from), &changes);
        check_upgrade(kind, &older)?;
        if let Ok(upgraded) = kind.upgrade(older, &fuzz::migration_context()) {
            let root = tempfile::tempdir().expect("a temporary folder");
            let document = history::example_document(kind.location());
            let context = KindContext {
                root: root.path(),
                document: &document,
                named_files: NamedFiles::Skip,
            };
            if let Err(error) = kind.load(upgraded.value, &context) {
                prop_assert_eq!(&error.kind, kind.id());
                prop_assert!(!error.problems.is_empty());
            }
        }
    }

    /// A document valid at its own version, with the fixture's shape and
    /// other values, becomes a document valid at the current version.
    #[test]
    fn a_valid_older_document_upgrades_to_a_valid_current_one(
        pick in any::<prop::sample::Index>(),
        tweaks in prop::collection::vec(fuzz::tweak(), 0..6),
    ) {
        let steps = steps();
        let (kind, from) = steps[pick.index(steps.len())];
        let older = fuzz::mutate(before_fixture(kind, from), &tweaks);
        check_upgrade(kind, &older)?;
        if crate::json_schema::validate(&snapshot(kind, from), &older).is_ok()
            && let Ok(upgraded) = kind.upgrade(older, &fuzz::migration_context())
        {
            let problems = crate::json_schema::validate(kind.schema(), &upgraded.value).err();
            prop_assert!(
                problems.is_none(),
                "{} from version {} upgrades to a document the current schema refuses: {:?}\n{}",
                kind.id(),
                from,
                problems,
                upgraded.value
            );
        }
    }

    #[test]
    fn upgrading_a_current_document_changes_nothing(
        pick in any::<prop::sample::Index>(),
        changes in changes(),
    ) {
        let engine = engine().expect("the engine kinds register");
        let kinds: Vec<&Kind> = engine.iter().collect();
        let kind = kinds[pick.index(kinds.len())];
        let current = fuzz::mutate(read(kind, history::EXAMPLE_FILE), &changes);
        if kind.require_current(&current).is_ok() {
            let upgraded = kind.upgrade(current.clone(), &fuzz::migration_context());
            prop_assert_eq!(
                upgraded.map(|upgraded| (upgraded.value, upgraded.migrated_from)),
                Ok((current, None))
            );
        } else {
            check_upgrade(kind, &current)?;
        }
    }
}

#[test]
fn every_fixture_chain_reaches_the_current_schema() {
    for (kind, from) in steps() {
        let older = before_fixture(kind, from);
        let upgraded = kind
            .upgrade(older.clone(), &fuzz::migration_context())
            .unwrap_or_else(|error| panic!("{} from v{from}: {error}", kind.id()));
        assert_eq!(upgraded.migrated_from, Some(from));
        if let Err(problems) = crate::json_schema::validate(kind.schema(), &upgraded.value) {
            panic!("{} from v{from}: {problems:?}", kind.id());
        }
    }
}

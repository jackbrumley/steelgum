//! Shared generators for the property tests of loaders, migrations and
//! scene operations: arbitrary JSON values, mutations of valid documents
//! and damage to file text.
//!
//! Every property test runs a bounded number of cases in the normal test
//! run, so verification stays fast. The optional nightly `cargo fuzz`
//! targets in `fuzz/` search the same loaders without a bound (see
//! `docs/hygiene.md`, Fuzzing). A failure a property test finds is fixed
//! at its source and its minimised input kept as an ordinary `#[test]`.

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use proptest::test_runner::Config;
use serde_json::{Map, Number, Value};

/// Set to a number of cases to run every property test longer than the
/// bounded count the normal test run uses, as in
/// `STEELGUM_FUZZ_CASES=20000 cargo test -p steelgum --lib fuzz`.
pub const CASES_VARIABLE: &str = "STEELGUM_FUZZ_CASES";

/// A test runner configuration with `cases` cases, or [`CASES_VARIABLE`]'s
/// count when it is set, and no regression files: minimised failures
/// become named `#[test]` functions instead.
pub fn config(cases: u32) -> Config {
    let cases = match std::env::var(CASES_VARIABLE) {
        Ok(count) => count
            .parse()
            .unwrap_or_else(|error| panic!("{CASES_VARIABLE}={count:?} is not a count: {error}")),
        Err(std::env::VarError::NotPresent) => cases,
        Err(error) => panic!("{CASES_VARIABLE}: {error}"),
    };
    Config {
        cases,
        failure_persistence: None,
        max_shrink_iters: 2048,
        ..Config::default()
    }
}

/// The repository's `schemas/` folder of kind histories.
pub fn schemas() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(crate::kinds::history::SCHEMAS_FOLDER)
}

/// The text of a file in one kind's history folder.
pub fn history_text(kind: &str, file: &str) -> String {
    let path = crate::kinds::history::kind_folder(&schemas(), kind).join(file);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The migration context of the fixture project, as the history checks
/// give migration steps: its UUID, `fixture.json` and its scenes' labels.
pub fn migration_context() -> crate::kinds::MigrationContext<'static> {
    use crate::kinds::history::{FIXTURE_DOCUMENT, FIXTURE_PROJECT, FIXTURE_SCENES};
    static LABELS: std::sync::OnceLock<crate::kinds::LabelIndex> = std::sync::OnceLock::new();
    let labels = LABELS.get_or_init(|| {
        let mut labels = crate::kinds::LabelIndex::default();
        for (scene, objects) in FIXTURE_SCENES {
            for object in *objects {
                labels.add(Path::new(scene), object);
            }
        }
        labels
    });
    let project = crate::identity::Uuid::parse(FIXTURE_PROJECT).expect("the fixture UUID parses");
    crate::kinds::MigrationContext::in_project(Path::new(FIXTURE_DOCUMENT), project)
        .with_labels(labels)
}

/// Keys Steelgum documents use, so generated objects hit real fields.
const KEYS: &[&str] = &[
    "kind",
    "version",
    "uuid",
    "id",
    "name",
    "objects",
    "groups",
    "members",
    "center",
    "size",
    "color",
    "blocks",
    "behavior",
    "target",
    "scene",
    "material",
    "properties",
    "steps",
];

/// Strings that mean something to a loader: kind IDs, UUIDs, labels.
const STRINGS: &[&str] = &[
    "",
    "steelgum.scene",
    "steelgum.project",
    "steelgum.surface-materials",
    "steelgum.unknown",
    "01900000-0000-7000-8000-000000000000",
    "00000000-0000-0000-0000-000000000000",
    "not-a-uuid",
    "door",
    "movement",
    "Bad Label",
    "../outside.json",
    "\u{0}",
    "\u{1F600}",
];

/// Numbers at the edges of every numeric type a loader reads.
fn edge_number() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::from(0)),
        Just(Value::from(-1)),
        Just(Value::from(u64::from(u32::MAX) + 1)),
        Just(Value::from(u64::MAX)),
        Just(Value::from(i64::MIN)),
        Just(Value::from(f64::MAX)),
        Just(Value::from(-f64::MAX)),
        Just(Value::from(f64::from(f32::MAX) * 2.0)),
        Just(Value::from(f64::MIN_POSITIVE)),
        Just(Value::from(1.5)),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>()
            .prop_filter_map("JSON numbers are finite", Number::from_f64)
            .prop_map(Value::Number),
    ]
}

fn string() -> impl Strategy<Value = String> {
    prop_oneof![
        proptest::sample::select(STRINGS).prop_map(str::to_owned),
        "\\PC{0,12}",
    ]
}

fn key() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => proptest::sample::select(KEYS).prop_map(str::to_owned),
        1 => "\\PC{0,8}",
    ]
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        edge_number(),
        string().prop_map(Value::String),
    ]
}

/// Any JSON value up to `depth` levels deep, its strings, keys and numbers
/// biased towards what Steelgum's loaders read.
pub fn json_value(depth: u32) -> impl Strategy<Value = Value> {
    leaf().prop_recursive(depth, 64, 6, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            proptest::collection::vec((key(), inner), 0..6)
                .prop_map(|entries| Value::Object(entries.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

/// One change to a document. A selector picks a node by its index in a
/// walk of the document, modulo the number of nodes.
#[derive(Clone, Debug)]
pub enum Mutation {
    /// Remove the selected node from its parent.
    Remove(usize),
    /// Replace the selected node with another value.
    Replace(usize, Value),
    /// Replace the selected leaf with another value of the same JSON type,
    /// so the document keeps its shape.
    Tweak(usize, Value),
    /// Add a member to the selected object, or an item to an array.
    Insert(usize, String, Value),
    /// Wrap the selected node in `depth` arrays.
    Nest(usize, usize),
}

/// Changes that may break a document's shape anywhere.
pub fn mutation() -> impl Strategy<Value = Mutation> {
    let selector = any::<usize>();
    prop_oneof![
        selector.prop_map(Mutation::Remove),
        (selector, json_value(3)).prop_map(|(at, value)| Mutation::Replace(at, value)),
        (selector, leaf()).prop_map(|(at, value)| Mutation::Tweak(at, value)),
        (selector, key(), json_value(2))
            .prop_map(|(at, key, value)| Mutation::Insert(at, key, value)),
        (selector, 1usize..100).prop_map(|(at, depth)| Mutation::Nest(at, depth)),
    ]
}

/// Changes that keep a document's shape: leaves take new values of their
/// own JSON type, so many results are still valid documents.
pub fn tweak() -> impl Strategy<Value = Mutation> {
    (any::<usize>(), leaf()).prop_map(|(at, value)| Mutation::Tweak(at, value))
}

/// Apply each mutation in turn.
pub fn mutate(mut value: Value, mutations: &[Mutation]) -> Value {
    for mutation in mutations {
        apply(&mut value, mutation);
    }
    value
}

fn apply(root: &mut Value, mutation: &Mutation) {
    let count = count_nodes(root);
    let at = |selector: usize| selector % count;
    match mutation {
        Mutation::Remove(selector) => {
            remove_node(root, at(*selector));
        }
        Mutation::Replace(selector, value) => *node_mut(root, at(*selector)) = value.clone(),
        Mutation::Tweak(selector, value) => {
            let node = node_mut(root, at(*selector));
            if same_type(node, value) {
                *node = value.clone();
            }
        }
        Mutation::Insert(selector, key, value) => match node_mut(root, at(*selector)) {
            Value::Object(object) => {
                object.insert(key.clone(), value.clone());
            }
            Value::Array(items) => items.push(value.clone()),
            _ => {}
        },
        Mutation::Nest(selector, depth) => {
            let node = node_mut(root, at(*selector));
            for _ in 0..*depth {
                *node = Value::Array(vec![node.take()]);
            }
        }
    }
}

fn same_type(left: &Value, right: &Value) -> bool {
    std::mem::discriminant(left) == std::mem::discriminant(right)
}

fn count_nodes(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(count_nodes).sum(),
        Value::Object(object) => object.values().map(count_nodes).sum(),
        _ => 0,
    }
}

/// The node at `index` in a pre-order walk.
fn node_mut(value: &mut Value, index: usize) -> &mut Value {
    if index == 0 {
        return value;
    }
    let mut skipped = 1;
    let children: Vec<&mut Value> = match value {
        Value::Array(items) => items.iter_mut().collect(),
        Value::Object(object) => object.values_mut().collect(),
        _ => unreachable!("the walk counted a child of a leaf"),
    };
    for child in children {
        let size = count_nodes(child);
        if index < skipped + size {
            return node_mut(child, index - skipped);
        }
        skipped += size;
    }
    unreachable!("the index is within the walk")
}

/// Remove the node at `index` in a pre-order walk; the root stays.
fn remove_node(value: &mut Value, index: usize) -> bool {
    if index == 0 {
        return false;
    }
    let mut skipped = 1;
    match value {
        Value::Array(items) => {
            for position in 0..items.len() {
                let size = count_nodes(&items[position]);
                if index == skipped {
                    items.remove(position);
                    return true;
                }
                if index < skipped + size {
                    return remove_node(&mut items[position], index - skipped);
                }
                skipped += size;
            }
        }
        Value::Object(object) => {
            let keys: Vec<String> = object.keys().cloned().collect();
            for key in keys {
                let size = object.get(&key).map_or(0, count_nodes);
                if index == skipped {
                    object.remove(&key);
                    return true;
                }
                if index < skipped + size {
                    let child = object.get_mut(&key).expect("the key was just listed");
                    return remove_node(child, index - skipped);
                }
                skipped += size;
            }
        }
        _ => {}
    }
    false
}

/// Damage to the bytes of a file, as a crash, a bad merge or a stray editor
/// leaves it.
#[derive(Clone, Debug)]
pub enum Damage {
    /// Keep only the first `n` bytes (modulo the length).
    Truncate(usize),
    /// Insert bytes, possibly not UTF-8, at a position.
    Insert(usize, Vec<u8>),
    /// Repeat a member right after the first `{`: a duplicate key.
    DuplicateKey(String, Value),
    /// Wrap the whole text in `depth` arrays.
    Nest(usize),
}

pub fn damage() -> impl Strategy<Value = Damage> {
    prop_oneof![
        any::<usize>().prop_map(Damage::Truncate),
        (any::<usize>(), proptest::collection::vec(any::<u8>(), 1..8))
            .prop_map(|(at, bytes)| Damage::Insert(at, bytes)),
        (key(), json_value(2)).prop_map(|(key, value)| Damage::DuplicateKey(key, value)),
        (1usize..300).prop_map(Damage::Nest),
    ]
}

/// The bytes of `text` after `damage`.
pub fn damaged(text: &str, damage: &Damage) -> Vec<u8> {
    let bytes = text.as_bytes();
    match damage {
        Damage::Truncate(length) => bytes[..length % (bytes.len() + 1)].to_vec(),
        Damage::Insert(at, inserted) => {
            let at = at % (bytes.len() + 1);
            [&bytes[..at], inserted, &bytes[at..]].concat()
        }
        Damage::DuplicateKey(key, value) => match text.find('{') {
            Some(at) => {
                let member = format!("{}: {value},", Value::String(key.clone()));
                format!("{}{member}{}", &text[..=at], &text[at + 1..]).into_bytes()
            }
            None => bytes.to_vec(),
        },
        Damage::Nest(depth) => {
            format!("{}{text}{}", "[".repeat(*depth), "]".repeat(*depth)).into_bytes()
        }
    }
}

#[test]
fn mutations_reach_every_node() {
    let document = serde_json::json!({"a": [1, {"b": 2}], "c": null});
    assert_eq!(count_nodes(&document), 6);
    let removed = mutate(document.clone(), &[Mutation::Remove(3)]);
    assert_eq!(removed, serde_json::json!({"a": [1], "c": null}));
    let tweaked = mutate(document.clone(), &[Mutation::Tweak(5, Value::from(3))]);
    assert_eq!(tweaked, document, "a tweak keeps the JSON type");
    let replaced = mutate(document, &[Mutation::Replace(2, Value::from("x"))]);
    assert_eq!(
        replaced,
        serde_json::json!({"a": ["x", {"b": 2}], "c": null})
    );
}

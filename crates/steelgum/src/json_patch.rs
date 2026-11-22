//! JSON Patch (RFC 6902) over [`Node`] trees, with two additions for keyed lists.
//!
//! - Inside an array, a pointer token `key=value` selects the one item whose
//!   `key` field equals `value`, for example `/weapons/id=m4a1/cycle_ticks`.
//!   Standard array tokens are only digits or `-`, so this cannot collide.
//! - `upsert` replaces the item of an array whose `key` field matches the new
//!   value's, or appends the value. `merge` applies an RFC 7396 merge patch to
//!   the object at `path`: `null` removes a field.

use serde::Deserialize;
use thiserror::Error;

use crate::json_text::{Node, pointer_tokens};

/// One patch operation.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PatchOp {
    Add {
        path: String,
        value: serde_json::Value,
    },
    Remove {
        path: String,
    },
    Replace {
        path: String,
        value: serde_json::Value,
    },
    Move {
        from: String,
        path: String,
    },
    Copy {
        from: String,
        path: String,
    },
    Test {
        path: String,
        value: serde_json::Value,
    },
    Upsert {
        path: String,
        key: String,
        value: serde_json::Value,
    },
    Merge {
        path: String,
        value: serde_json::Value,
    },
}

#[derive(Debug, Error, PartialEq)]
#[error("patch operation {index} ({op}) failed: {message}")]
pub struct PatchError {
    pub index: usize,
    pub op: &'static str,
    pub message: String,
}

impl PatchOp {
    fn name(&self) -> &'static str {
        match self {
            Self::Add { .. } => "add",
            Self::Remove { .. } => "remove",
            Self::Replace { .. } => "replace",
            Self::Move { .. } => "move",
            Self::Copy { .. } => "copy",
            Self::Test { .. } => "test",
            Self::Upsert { .. } => "upsert",
            Self::Merge { .. } => "merge",
        }
    }

    /// The pointer this operation writes, for reporting what changed.
    pub fn target(&self) -> &str {
        match self {
            Self::Add { path, .. }
            | Self::Remove { path }
            | Self::Replace { path, .. }
            | Self::Move { path, .. }
            | Self::Copy { path, .. }
            | Self::Test { path, .. }
            | Self::Upsert { path, .. }
            | Self::Merge { path, .. } => path,
        }
    }
}

/// Apply every operation in order. Any failure leaves `document` unchanged.
pub fn apply(document: &mut Node, ops: &[PatchOp]) -> Result<(), PatchError> {
    let mut working = document.clone();
    for (index, op) in ops.iter().enumerate() {
        apply_one(&mut working, op).map_err(|message| PatchError {
            index,
            op: op.name(),
            message,
        })?;
    }
    *document = working;
    Ok(())
}

fn apply_one(document: &mut Node, op: &PatchOp) -> Result<(), String> {
    match op {
        PatchOp::Add { path, value } => add(document, path, Node::from_value(value)),
        PatchOp::Remove { path } => remove(document, path).map(drop),
        PatchOp::Replace { path, value } => {
            *resolve_mut(document, path)? = Node::from_value(value);
            Ok(())
        }
        PatchOp::Move { from, path } => {
            if path.starts_with(&format!("{from}/")) {
                return Err(format!("cannot move {from} into itself"));
            }
            let value = remove(document, from)?;
            add(document, path, value)
        }
        PatchOp::Copy { from, path } => {
            let value = resolve_mut(document, from)?.clone();
            add(document, path, value)
        }
        PatchOp::Test { path, value } => {
            let found = resolve_mut(document, path)?;
            if found.to_value().map_err(|error| error.to_string())? != *value {
                return Err(format!(
                    "{path} is {}, not the tested value",
                    found.to_json()
                ));
            }
            Ok(())
        }
        PatchOp::Upsert { path, key, value } => {
            let value = Node::from_value(value);
            let id = value
                .get(key)
                .filter(|id| matches!(id, Node::String(_) | Node::Number(_)))
                .ok_or_else(|| format!("the upserted value needs a string or number {key:?}"))?
                .clone();
            let Node::Array(items) = resolve_mut(document, path)? else {
                return Err(format!("{path} is not an array"));
            };
            match items.iter().position(|item| item.get(key) == Some(&id)) {
                Some(at) => items[at] = value,
                None => items.push(value),
            }
            Ok(())
        }
        PatchOp::Merge { path, value } => {
            let target = resolve_mut(document, path)?;
            if !matches!(target, Node::Object(_)) || !value.is_object() {
                return Err(format!(
                    "merge needs an object at {path} and an object value"
                ));
            }
            merge(target, value);
            Ok(())
        }
    }
}

fn merge(target: &mut Node, patch: &serde_json::Value) {
    let (Node::Object(entries), serde_json::Value::Object(patch)) = (&mut *target, patch) else {
        *target = Node::from_value(patch);
        return;
    };
    for (key, value) in patch {
        let existing = entries.iter().position(|(name, _)| name == key);
        match (existing, value) {
            (Some(at), serde_json::Value::Null) => {
                entries.remove(at);
            }
            (None, serde_json::Value::Null) => {}
            (Some(at), value) if value.is_object() => merge(&mut entries[at].1, value),
            (Some(at), value) => entries[at].1 = Node::from_value(value),
            (None, value) => {
                let mut node = Node::Object(Vec::new());
                merge(&mut node, value);
                entries.push((key.clone(), node));
            }
        }
    }
}

/// Find the index an array token names: a number, or a `key=value` match.
fn array_index(items: &[Node], token: &str) -> Result<usize, String> {
    if let Some((key, wanted)) = token.split_once('=') {
        let matches: Vec<usize> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| match item.get(key) {
                Some(Node::String(text)) => text == wanted,
                Some(Node::Number(literal)) => literal == wanted,
                _ => false,
            })
            .map(|(at, _)| at)
            .collect();
        return match matches[..] {
            [at] => Ok(at),
            [] => Err(format!("no item has {key} = {wanted:?}")),
            _ => Err(format!("several items have {key} = {wanted:?}")),
        };
    }
    if token.is_empty()
        || !token.bytes().all(|byte| byte.is_ascii_digit())
        || token.len() > 1 && token.starts_with('0')
    {
        return Err(format!("{token:?} is not an array index"));
    }
    token
        .parse::<usize>()
        .ok()
        .filter(|at| *at < items.len())
        .ok_or_else(|| format!("index {token} is past the end of the array"))
}

fn child_mut<'a>(node: &'a mut Node, token: &str) -> Result<&'a mut Node, String> {
    match node {
        Node::Object(entries) => entries
            .iter_mut()
            .find(|(key, _)| key == token)
            .map(|(_, value)| value)
            .ok_or_else(|| format!("no field {token:?}")),
        Node::Array(items) => {
            let at = array_index(items, token)?;
            Ok(&mut items[at])
        }
        other => Err(format!("cannot look up {token:?} in a {}", other.kind())),
    }
}

fn resolve_mut<'a>(document: &'a mut Node, path: &str) -> Result<&'a mut Node, String> {
    pointer_tokens(path)?
        .iter()
        .try_fold(document, |node, token| child_mut(node, token))
        .map_err(|error| format!("{path}: {error}"))
}

/// The parent of `path` and the final token.
fn parent_mut<'a>(document: &'a mut Node, path: &str) -> Result<(&'a mut Node, String), String> {
    let mut tokens = pointer_tokens(path)?;
    let last = tokens
        .pop()
        .ok_or_else(|| "the whole document cannot be added or removed".to_owned())?;
    let parent = tokens
        .iter()
        .try_fold(document, |node, token| child_mut(node, token))
        .map_err(|error| format!("{path}: {error}"))?;
    Ok((parent, last))
}

fn add(document: &mut Node, path: &str, value: Node) -> Result<(), String> {
    let (parent, last) = parent_mut(document, path)?;
    match parent {
        Node::Object(entries) => {
            match entries.iter_mut().find(|(key, _)| *key == last) {
                Some((_, existing)) => *existing = value,
                None => entries.push((last, value)),
            }
            Ok(())
        }
        Node::Array(items) => {
            let at = if last == "-" {
                items.len()
            } else if last.contains('=') {
                array_index(items, &last)?
            } else {
                let at = last
                    .parse::<usize>()
                    .map_err(|_| format!("{last:?} is not an array index"))?;
                if at > items.len() {
                    return Err(format!("index {at} is past the end of the array"));
                }
                at
            };
            items.insert(at, value);
            Ok(())
        }
        other => Err(format!("{path}: cannot add to a {}", other.kind())),
    }
}

fn remove(document: &mut Node, path: &str) -> Result<Node, String> {
    let (parent, last) = parent_mut(document, path)?;
    match parent {
        Node::Object(entries) => {
            let at = entries
                .iter()
                .position(|(key, _)| *key == last)
                .ok_or_else(|| format!("{path}: no field {last:?}"))?;
            Ok(entries.remove(at).1)
        }
        Node::Array(items) => {
            let at = array_index(items, &last).map_err(|error| format!("{path}: {error}"))?;
            Ok(items.remove(at))
        }
        other => Err(format!("{path}: cannot remove from a {}", other.kind())),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn patched(document: &str, ops: serde_json::Value) -> Result<String, PatchError> {
        let mut node = Node::parse(document).unwrap();
        let ops: Vec<PatchOp> = serde_json::from_value(ops).unwrap();
        apply(&mut node, &ops)?;
        Ok(node.to_json())
    }

    const CATALOGUE: &str = r#"{"weapons":[{"id":"m4a1","ticks":4},{"id":"ak","ticks":5}]}"#;

    #[test]
    fn applies_standard_operations_in_order() {
        let result = patched(
            CATALOGUE,
            json!([
                {"op": "test", "path": "/weapons/0/id", "value": "m4a1"},
                {"op": "replace", "path": "/weapons/1/ticks", "value": 6},
                {"op": "add", "path": "/weapons/-", "value": {"id": "pistol", "ticks": 9}},
                {"op": "copy", "from": "/weapons/0/ticks", "path": "/default"},
                {"op": "move", "from": "/default", "path": "/fallback"},
                {"op": "remove", "path": "/weapons/0"}
            ]),
        );
        assert_eq!(
            result.unwrap(),
            r#"{"weapons":[{"id":"ak","ticks":6},{"id":"pistol","ticks":9}],"fallback":4}"#
        );
    }

    #[test]
    fn selects_upserts_and_merges_keyed_items() {
        let result = patched(
            CATALOGUE,
            json!([
                {"op": "replace", "path": "/weapons/id=ak/ticks", "value": 7},
                {"op": "upsert", "path": "/weapons", "key": "id", "value": {"id": "m4a1", "ticks": 3}},
                {"op": "upsert", "path": "/weapons", "key": "id", "value": {"id": "smg", "ticks": 2}},
                {"op": "merge", "path": "/weapons/id=smg", "value": {"ticks": null, "auto": true}}
            ]),
        );
        assert_eq!(
            result.unwrap(),
            r#"{"weapons":[{"id":"m4a1","ticks":3},{"id":"ak","ticks":7},{"id":"smg","auto":true}]}"#
        );
    }

    #[test]
    fn a_failure_names_the_operation_and_changes_nothing() {
        let mut node = Node::parse(CATALOGUE).unwrap();
        let ops: Vec<PatchOp> = serde_json::from_value(json!([
            {"op": "replace", "path": "/weapons/0/ticks", "value": 1},
            {"op": "test", "path": "/weapons/id=ak/ticks", "value": 9}
        ]))
        .unwrap();
        let error = apply(&mut node, &ops).unwrap_err();
        assert_eq!((error.index, error.op), (1, "test"));
        assert_eq!(node, Node::parse(CATALOGUE).unwrap());
        for path in ["/weapons/2", "/weapons/id=none", "/weapons/01", "/missing"] {
            let error = patched(CATALOGUE, json!([{"op": "remove", "path": path}]));
            assert!(error.is_err(), "{path}");
        }
    }
}

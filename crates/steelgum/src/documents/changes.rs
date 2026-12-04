//! The values a patch changed, before and after, for review and `dry_run`.

use serde::Serialize;
use serde_json::Value;

use crate::json_patch::PatchOp;
use crate::json_text::Node;

/// One value a patch wrote. A missing side means the value was absent.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ValueChange {
    pub pointer: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<Value>,
}

/// Compare each place the patch wrote between the original and final trees.
pub(super) fn value_changes(before: &Node, after: &Node, patch: &[PatchOp]) -> Vec<ValueChange> {
    let mut pointers: Vec<String> = Vec::new();
    for op in patch {
        let written = match op {
            PatchOp::Test { .. } => continue,
            PatchOp::Move { from, path } => vec![from.clone(), path.clone()],
            // An upserted item is named by its key, so the change shows the item, not the list.
            PatchOp::Upsert { path, key, value } => match value.get(key) {
                Some(Value::String(id)) => vec![format!("{path}/{key}={id}")],
                Some(id @ Value::Number(_)) => vec![format!("{path}/{key}={id}")],
                _ => vec![path.clone()],
            },
            _ => vec![op.target().to_owned()],
        };
        for pointer in written {
            if !pointers.contains(&pointer) {
                pointers.push(pointer);
            }
        }
    }
    pointers
        .into_iter()
        .map(|pointer| ValueChange {
            // An append adds a new last item; nothing stood there before.
            before: if pointer.ends_with("/-") {
                None
            } else {
                lookup(before, &pointer)
            },
            after: lookup(after, &pointer),
            pointer,
        })
        .filter(|change| change.before != change.after)
        .collect()
}

/// The value at a pointer, where a final `-` names an array's last item, as
/// an appended value ends up.
fn lookup(node: &Node, pointer: &str) -> Option<Value> {
    let found = match pointer.strip_suffix("/-") {
        Some(array) => match node.pointer(array)? {
            Node::Array(items) => items.last(),
            _ => None,
        },
        None => node.pointer(pointer),
    };
    found.and_then(|node| node.to_value().ok())
}

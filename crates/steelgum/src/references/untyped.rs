//! Exact string matches in data Steelgum has no types for: registered game
//! data documents and the game-owned fields of playtest routes.

use std::path::Path;

use super::files::ProjectFiles;
use super::scan::ROUTE_FIELDS;
use super::{Problem, RefKind, Reference, token};
use crate::json_text::Node;

/// String values and object keys equal to `id`, and the data documents that
/// are not valid JSON. Playtest parse errors are reported by the typed scan.
pub(super) fn matches(files: &ProjectFiles, id: &str) -> (Vec<Reference>, Vec<Problem>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for (path, text) in &files.data {
        match Node::parse(text) {
            Ok(node) => walk(path, String::new(), &node, id, &mut found),
            Err(error) => problems.push(Problem {
                file: path.clone(),
                message: format!("invalid JSON: {error}"),
            }),
        }
    }
    for (path, text) in &files.playtests {
        let Ok(Node::Object(entries)) = Node::parse(text) else {
            continue;
        };
        for (key, value) in &entries {
            if !ROUTE_FIELDS.contains(&key.as_str()) {
                let pointer = format!("/{}", token(key));
                check_key(path, &pointer, key, id, &mut found);
                walk(path, pointer, value, id, &mut found);
            }
        }
    }
    (found, problems)
}

fn walk(file: &Path, pointer: String, node: &Node, id: &str, found: &mut Vec<Reference>) {
    match node {
        Node::String(text) if text == id => found.push(untyped(file, pointer, id, false)),
        Node::Array(items) => {
            for (at, item) in items.iter().enumerate() {
                walk(file, format!("{pointer}/{at}"), item, id, found);
            }
        }
        Node::Object(entries) => {
            for (key, value) in entries {
                let child = format!("{pointer}/{}", token(key));
                check_key(file, &child, key, id, found);
                walk(file, child, value, id, found);
            }
        }
        _ => {}
    }
}

fn check_key(file: &Path, pointer: &str, key: &str, id: &str, found: &mut Vec<Reference>) {
    if key == id {
        found.push(untyped(file, pointer.to_owned(), id, true));
    }
}

fn untyped(file: &Path, pointer: String, id: &str, key: bool) -> Reference {
    let kind = if key {
        RefKind::DataKey
    } else {
        RefKind::DataValue
    };
    Reference {
        id: id.to_owned(),
        file: file.to_owned(),
        pointer,
        kind,
        label: kind.label(),
        target: None,
        scene: None,
        key,
        holder: None,
    }
}

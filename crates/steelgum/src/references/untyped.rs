//! Exact string matches in data Steelgum has no types for: registered game
//! data documents and the game-owned fields of playtest routes.

use std::collections::BTreeSet;
use std::path::Path;

use super::files::SearchedFiles;
use super::{Problem, RefKind, Reference, token};
use crate::json_text::Node;
use steelgum_platform::error_chain::ErrorChain;

/// String values and object keys equal to `id`, and the data documents that
/// are not valid JSON. In playtest routes, the values the typed scan read
/// (`typed`) are skipped. Playtest parse errors are reported by the typed scan.
pub(super) fn matches(
    files: &SearchedFiles,
    typed: &[Reference],
    id: &str,
) -> (Vec<Reference>, Vec<Problem>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for (path, text) in &files.data {
        match Node::parse(text) {
            Ok(node) => walk(path, String::new(), &node, id, &mut found),
            Err(error) => problems.push(Problem {
                file: path.clone(),
                message: format!("invalid JSON: {}", ErrorChain(&error)),
            }),
        }
    }
    for (path, text) in &files.playtests {
        let Ok(node) = Node::parse(text) else {
            continue;
        };
        let skip: BTreeSet<&str> = typed
            .iter()
            .filter(|reference| reference.file == *path)
            .map(|reference| reference.pointer.as_str())
            .collect();
        let mut route = Vec::new();
        walk(path, String::new(), &node, id, &mut route);
        found.extend(
            route
                .into_iter()
                .filter(|found| !skip.contains(found.pointer.as_str())),
        );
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
                if key == id {
                    found.push(untyped(file, child.clone(), id, true));
                }
                walk(file, child, value, id, found);
            }
        }
        _ => {}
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
        uuid: None,
        scenes: Vec::new(),
        key,
        holder: None,
    }
}

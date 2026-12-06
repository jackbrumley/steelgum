//! Turn serde's positional parse errors into named fields.
//!
//! Every Steelgum file type denies unknown fields, so a file written for a
//! newer engine fails with an error at a line and column. This module finds
//! the JSON Pointer at that position, and removes each unknown field in turn
//! so one check names every field the engine does not support.

use serde_json::Value;

use super::ProblemKind;

/// Stop after this many unknown fields in one file; the rest are reported as one.
const MAX_UNKNOWN_FIELDS: usize = 64;

/// A field-level problem found while deserializing one file.
#[derive(Debug, PartialEq)]
pub(super) struct FieldProblem {
    pub pointer: String,
    pub kind: ProblemKind,
    pub message: String,
}

/// Deserialize `text` with `parse`, naming each unknown field and then the
/// first other error. An empty list means the file deserializes.
pub(super) fn field_problems(
    text: &str,
    parse: impl Fn(&str) -> Result<(), serde_json::Error>,
) -> Vec<FieldProblem> {
    let mut text = text.to_owned();
    let mut problems = Vec::new();
    while let Err(error) = parse(&text) {
        let (pointer, message) = locate(&text, &error);
        let Some(field) = quoted_after(&message, "unknown field `") else {
            let kind = if message.starts_with("unknown variant") {
                ProblemKind::UnknownValue
            } else {
                ProblemKind::Invalid
            };
            problems.push(FieldProblem {
                pointer,
                kind,
                message,
            });
            break;
        };
        let pointer = field_pointer(&text, pointer, field);
        let removed = remove(&text, &pointer);
        problems.push(FieldProblem {
            pointer,
            kind: ProblemKind::UnknownField,
            message: format!("unknown field `{field}`: this Steelgum does not support it"),
        });
        match removed {
            Some(next) if problems.len() < MAX_UNKNOWN_FIELDS => text = next,
            Some(_) => {
                problems.push(FieldProblem {
                    pointer: String::new(),
                    kind: ProblemKind::UnknownField,
                    message: format!("stopped after {MAX_UNKNOWN_FIELDS} unknown fields"),
                });
                break;
            }
            // The position did not lead to the field, so a second pass would
            // report it again. Stop with what was named.
            None => break,
        }
    }
    problems
}

/// The JSON Pointer at a serde error's position and its message without the position.
pub(super) fn locate(text: &str, error: &serde_json::Error) -> (String, String) {
    let full = steelgum_platform::error_chain::ErrorChain(error).to_string();
    let suffix = format!(" at line {} column {}", error.line(), error.column());
    let message = full.strip_suffix(&suffix).unwrap_or(&full).to_owned();
    if error.line() == 0 {
        return (String::new(), message);
    }
    (pointer_at(text, error.line(), error.column()), message)
}

fn quoted_after<'a>(message: &'a str, prefix: &str) -> Option<&'a str> {
    let rest = message.split_once(prefix)?.1;
    Some(rest.split_once('`')?.0)
}

/// Serde reports some unknown fields, such as those inside an internally
/// tagged enum, after the enclosing object rather than after the key. Then
/// the field is the one object member of that name below the position.
fn field_pointer(text: &str, pointer: String, field: &str) -> String {
    let escaped = escape(field);
    if pointer.rsplit('/').next() == Some(escaped.as_str()) {
        return pointer;
    }
    let Some(value) = crate::json_text::parse_value(text.as_bytes())
        .ok()
        .and_then(|value| value.pointer(&pointer).cloned())
    else {
        return pointer;
    };
    let mut found = Vec::new();
    members_named(&value, field, &pointer, &mut found);
    match found.as_slice() {
        [only] => only.clone(),
        _ => pointer,
    }
}

fn members_named(value: &Value, field: &str, at: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let pointer = format!("{at}/{}", escape(key));
                if key == field {
                    found.push(pointer.clone());
                }
                members_named(child, field, &pointer, found);
            }
        }
        Value::Array(items) => {
            for (index, child) in items.iter().enumerate() {
                members_named(child, field, &format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

/// The text with the object member at `pointer` removed, or None if there is none.
fn remove(text: &str, pointer: &str) -> Option<String> {
    let mut value = crate::json_text::parse_value(text.as_bytes()).ok()?;
    let (parent, last) = pointer.rsplit_once('/')?;
    let key = last.replace("~1", "/").replace("~0", "~");
    value.pointer_mut(parent)?.as_object_mut()?.remove(&key)?;
    serde_json::to_string_pretty(&value).ok()
}

fn escape(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

enum Frame {
    Object { key: Option<String>, in_value: bool },
    Array { index: usize, started: bool },
}

/// The JSON Pointer of the member or item being read when the parser
/// stopped at a 1-based line and column, in text that is valid up to there.
pub(super) fn pointer_at(text: &str, line: usize, column: usize) -> String {
    let line_start: usize = text
        .split_inclusive('\n')
        .take(line.saturating_sub(1))
        .map(str::len)
        .sum();
    let end = (line_start + column).min(text.len());
    let bytes = text.as_bytes();
    let mut stack: Vec<Frame> = Vec::new();
    let mut at = 0;
    while at < end {
        let byte = bytes[at];
        if !byte.is_ascii_whitespace()
            && !matches!(byte, b']' | b',')
            && let Some(Frame::Array { started, .. }) = stack.last_mut()
        {
            *started = true;
        }
        match byte {
            b'{' => stack.push(Frame::Object {
                key: None,
                in_value: false,
            }),
            b'[' => stack.push(Frame::Array {
                index: 0,
                started: false,
            }),
            b'}' | b']' => {
                stack.pop();
            }
            b':' => {
                if let Some(Frame::Object { in_value, .. }) = stack.last_mut() {
                    *in_value = true;
                }
            }
            b',' => match stack.last_mut() {
                Some(Frame::Object { key, in_value }) => {
                    *key = None;
                    *in_value = false;
                }
                Some(Frame::Array { index, .. }) => *index += 1,
                None => {}
            },
            b'"' => {
                let close = string_end(bytes, at);
                if let Some(Frame::Object {
                    key,
                    in_value: false,
                }) = stack.last_mut()
                {
                    *key = serde_json::from_str(&text[at..close]).ok();
                }
                at = close;
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    stack
        .iter()
        .filter_map(|frame| match frame {
            Frame::Object { key, .. } => key.as_deref().map(escape),
            Frame::Array { index, started } => started.then(|| index.to_string()),
        })
        .fold(String::new(), |pointer, token| format!("{pointer}/{token}"))
}

/// The byte just after the string that opens at `start`.
fn string_end(bytes: &[u8], start: usize) -> usize {
    let mut at = start + 1;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 2,
            b'"' => return at + 1,
            _ => at += 1,
        }
    }
    bytes.len()
}

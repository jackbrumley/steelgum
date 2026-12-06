//! Replace only the parts of a JSON document that changed.

use std::ops::Range;

use serde_json::value::RawValue;

use super::{Entries, Node};

/// How numbers are compared when deciding whether a value changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Numbers {
    /// Equal when their literals or their `f64` values match.
    Exact,
    /// Equal when they round to the same `f32`, for data the engine stores
    /// as `f32`, such as scene coordinates.
    F32,
}

/// A parsed node with the byte ranges it and its children occupy.
struct Spanned {
    range: Range<usize>,
    kind: Kind,
}

enum Kind {
    /// Each entry's key starts at its `usize` offset.
    Object(Vec<(String, usize, Spanned)>),
    Array(Vec<Spanned>),
    Leaf(Node),
}

/// Rewrite `original` so it holds `new`, keeping every unchanged span byte
/// for byte. New values copy the layout of their neighbours.
pub fn rewrite(original: &str, new: &Node, numbers: Numbers) -> Result<String, serde_json::Error> {
    let raw: &RawValue = serde_json::from_str(original)?;
    let root = spanned(original, raw.get())?;
    let mut edits = Vec::new();
    Writer {
        source: original,
        numbers,
    }
    .node(&root, new, &mut edits);
    // Apply from the end so earlier offsets stay valid. A removal that starts
    // where an insertion does is applied first, so it cannot remove the insertion.
    edits.sort_by(|a: &(Range<usize>, String), b| {
        b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end))
    });
    let mut text = original.to_owned();
    for (range, replacement) in edits {
        text.replace_range(range, &replacement);
    }
    Ok(text)
}

fn offset(source: &str, part: &str) -> usize {
    part.as_ptr().addr() - source.as_ptr().addr()
}

fn spanned(source: &str, text: &str) -> Result<Spanned, serde_json::Error> {
    let start = offset(source, text);
    let range = start..start + text.len();
    let kind = match text.as_bytes().first() {
        Some(b'{') => {
            let Entries(entries) = serde_json::from_str(text)?;
            let mut boundary = start + 1;
            let mut children = Vec::with_capacity(entries.len());
            for (key, raw) in entries {
                let child = spanned(source, raw.get())?;
                let key_offset =
                    source[boundary..child.range.start]
                        .find('"')
                        .ok_or_else(|| {
                            <serde_json::Error as serde::de::Error>::custom(format!(
                                "object entry {key:?} has no key before byte {}",
                                child.range.start
                            ))
                        })?;
                let key_start = boundary + key_offset;
                boundary = child.range.end;
                children.push((key, key_start, child));
            }
            Kind::Object(children)
        }
        Some(b'[') => {
            let items: Vec<&RawValue> = serde_json::from_str(text)?;
            Kind::Array(
                items
                    .into_iter()
                    .map(|raw| spanned(source, raw.get()))
                    .collect::<Result<_, _>>()?,
            )
        }
        _ => Kind::Leaf(Node::from_raw(text)?),
    };
    Ok(Spanned { range, kind })
}

struct Writer<'a> {
    source: &'a str,
    numbers: Numbers,
}

type Edits = Vec<(Range<usize>, String)>;

impl Writer<'_> {
    fn same(&self, old: &Spanned, new: &Node) -> bool {
        match (&old.kind, new) {
            (Kind::Leaf(Node::Number(a)), Node::Number(b)) => a == b || self.same_number(a, b),
            (Kind::Leaf(old), new) => old == new,
            (Kind::Array(items), Node::Array(new)) => {
                items.len() == new.len()
                    && items.iter().zip(new).all(|(old, new)| self.same(old, new))
            }
            (Kind::Object(entries), Node::Object(new)) => {
                entries.len() == new.len()
                    && entries.iter().all(|(key, _, old)| {
                        new.iter()
                            .find(|(name, _)| name == key)
                            .is_some_and(|(_, new)| self.same(old, new))
                    })
            }
            _ => false,
        }
    }

    fn same_number(&self, a: &str, b: &str) -> bool {
        match self.numbers {
            Numbers::Exact => a.parse::<f64>().ok() == b.parse::<f64>().ok(),
            Numbers::F32 => a.parse::<f32>().ok() == b.parse::<f32>().ok(),
        }
    }

    fn text(&self, range: &Range<usize>) -> &str {
        &self.source[range.clone()]
    }

    /// Whether a value written in the place of `node` puts a space after
    /// its commas and colons: as `node` itself does when it holds either,
    /// otherwise as the line it sits on does, so an empty array in compact
    /// text stays compact. A line with neither, such as an empty array on
    /// its own line, gets the spaced style.
    fn spaced(&self, node: &Spanned) -> bool {
        let range = &node.range;
        let line_start = self.source[..range.start]
            .rfind('\n')
            .map_or(0, |at| at + 1);
        let line_end = self.source[range.end..]
            .find('\n')
            .map_or(self.source.len(), |at| range.end + at);
        separator_style(self.text(range))
            .or_else(|| separator_style(&self.source[line_start..line_end]))
            .unwrap_or(true)
    }

    fn node(&self, old: &Spanned, new: &Node, edits: &mut Edits) {
        if self.same(old, new) {
            return;
        }
        match (&old.kind, new) {
            (Kind::Object(entries), Node::Object(new)) if !entries.is_empty() => {
                self.object(old, entries, new, edits)
            }
            (Kind::Array(items), Node::Array(new)) if !items.is_empty() && !new.is_empty() => {
                self.array(old, items, new, edits)
            }
            _ => edits.push((old.range.clone(), self.render_in_place(old, new))),
        }
    }

    fn object(
        &self,
        old: &Spanned,
        entries: &[(String, usize, Spanned)],
        new: &[(String, Node)],
        edits: &mut Edits,
    ) {
        let kept = |key: &str| new.iter().any(|(name, _)| name == key);
        if !entries.iter().any(|(key, _, _)| kept(key)) {
            edits.push((
                old.range.clone(),
                self.render_in_place(old, &Node::Object(new.to_vec())),
            ));
            return;
        }
        for (index, (key, key_start, child)) in entries.iter().enumerate() {
            match new.iter().find(|(name, _)| name == key) {
                Some((_, value)) => self.node(child, value, edits),
                None => {
                    let kept_after = entries[index + 1..].iter().any(|(key, _, _)| kept(key));
                    // With no kept entry after it, a kept entry precedes it,
                    // and the removal takes the comma after that entry.
                    let range = if kept_after {
                        *key_start..entries[index + 1].1
                    } else {
                        entries[index - 1].2.range.end..child.range.end
                    };
                    edits.push((range, String::new()));
                }
            }
        }
        let added: Vec<_> = new
            .iter()
            .filter(|(name, _)| !entries.iter().any(|(key, _, _)| key == name))
            .collect();
        if added.is_empty() {
            return;
        }
        let (Some((_, first_key, first)), Some(_)) = (entries.first(), entries.last()) else {
            edits.push((
                old.range.clone(),
                self.render_in_place(old, &Node::Object(new.to_vec())),
            ));
            return;
        };
        let key_end = first_key + string_length(&self.source[*first_key..]);
        let colon = &self.source[key_end..first.range.start];
        let spaced = colon.contains(' ');
        let separator = match entries.get(1) {
            Some((_, second_key, _)) => self.source[first.range.end..*second_key]
                .trim_start()
                .trim_start_matches(',')
                .to_owned(),
            None => self.lone_separator(old.range.start + 1..*first_key, spaced),
        };
        let indent = indentation_of_separator(&separator);
        let sibling = entries
            .iter()
            .map(|(_, _, child)| child)
            .find(|child| !matches!(child.kind, Kind::Leaf(_)));
        // Each new member goes after the member before it in the new
        // order, so a header or an identity lands where its type writes it.
        // Members with no kept member before them go before the first one.
        let mut insertions: Vec<(usize, String)> = Vec::new();
        for (key, value) in added {
            let at = new.iter().position(|(name, _)| name == key).unwrap_or(0);
            let anchor = new[..at].iter().rev().find_map(|(name, _)| {
                entries
                    .iter()
                    .find(|(old, _, _)| old == name)
                    .map(|(_, _, child)| child.range.end)
            });
            let mut member = String::new();
            push_string(key, &mut member);
            member.push_str(colon);
            match sibling {
                Some(sibling) if !self.text(&sibling.range).contains('\n') => {
                    render_compact(value, spaced, &mut member)
                }
                _ if separator.contains('\n') => render_pretty(value, &indent, &mut member),
                _ => render_compact(value, spaced, &mut member),
            }
            let (position, text) = match anchor {
                Some(end) => (end, format!(",{separator}{member}")),
                None => (*first_key, format!("{member},{separator}")),
            };
            match insertions.iter_mut().find(|(at, _)| *at == position) {
                Some((_, existing)) => existing.push_str(&text),
                None => insertions.push((position, text)),
            }
        }
        for (position, text) in insertions {
            edits.push((position..position, text));
        }
    }

    fn array(&self, old: &Spanned, items: &[Spanned], new: &[Node], edits: &mut Edits) {
        let (lo, ln) = (items.len(), new.len());
        let prefix = (0..lo.min(ln))
            .take_while(|&at| self.same(&items[at], &new[at]))
            .count();
        let suffix = (0..lo.min(ln) - prefix)
            .take_while(|&back| self.same(&items[lo - 1 - back], &new[ln - 1 - back]))
            .count();
        let (old_middle, new_middle) = (prefix..lo - suffix, prefix..ln - suffix);
        if old_middle.len() == new_middle.len() {
            for at in old_middle {
                self.node(&items[at], &new[at], edits);
            }
            return;
        }
        let separator = match items.get(1) {
            Some(second) => self.source[items[0].range.end..second.range.start]
                .trim_start()
                .trim_start_matches(',')
                .to_owned(),
            None => {
                self.lone_separator(old.range.start + 1..items[0].range.start, self.spaced(old))
            }
        };
        let neighbour = &items[prefix.min(lo - 1)];
        let rendered: Vec<String> = new[new_middle.clone()]
            .iter()
            .map(|value| self.render_like(neighbour, &separator, value))
            .collect();
        let joined = rendered.join(&format!(",{separator}"));
        let edit = if old_middle.is_empty() {
            if prefix < lo {
                let at = items[prefix].range.start;
                (at..at, format!("{joined},{separator}"))
            } else {
                let at = items[lo - 1].range.end;
                (at..at, format!(",{separator}{joined}"))
            }
        } else if new_middle.is_empty() {
            if old_middle.end < lo {
                (
                    items[old_middle.start].range.start..items[old_middle.end].range.start,
                    String::new(),
                )
            } else {
                (
                    items[old_middle.start - 1].range.end..items[old_middle.end - 1].range.end,
                    String::new(),
                )
            }
        } else {
            (
                items[old_middle.start].range.start..items[old_middle.end - 1].range.end,
                joined,
            )
        };
        edits.push(edit);
    }

    /// The separator for a container with one entry: its own leading space.
    fn lone_separator(&self, leading: Range<usize>, spaced: bool) -> String {
        let leading = &self.source[leading];
        if leading.contains('\n') {
            leading.to_owned()
        } else if spaced {
            " ".into()
        } else {
            String::new()
        }
    }

    /// Render a new array item in the style of an existing one.
    fn render_like(&self, neighbour: &Spanned, separator: &str, value: &Node) -> String {
        let text = self.text(&neighbour.range);
        let mut out = String::new();
        if text.contains('\n') {
            render_pretty(value, &indentation_of_separator(separator), &mut out);
        } else {
            render_compact(value, self.spaced(neighbour), &mut out);
        }
        out
    }

    /// Render a replacement for a whole node at its current position.
    fn render_in_place(&self, old: &Spanned, value: &Node) -> String {
        let text = self.text(&old.range);
        let mut out = String::new();
        if text.contains('\n') {
            let line_start = self.source[..old.range.start]
                .rfind('\n')
                .map_or(0, |at| at + 1);
            let line = &self.source[line_start..old.range.start];
            let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
            render_pretty(value, &indent, &mut out);
        } else {
            render_compact(value, self.spaced(old), &mut out);
        }
        out
    }
}

/// The indentation after the last line break of a separator.
fn indentation_of_separator(separator: &str) -> String {
    separator
        .rsplit_once('\n')
        .map_or_else(String::new, |(_, indent)| indent.to_owned())
}

/// Whether JSON text puts a space after its first comma or colon outside a
/// string, or `None` when it has neither, such as a scalar or an empty
/// container.
fn separator_style(text: &str) -> Option<bool> {
    let bytes = text.as_bytes();
    let mut in_string = false;
    let mut escaped = false;
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            _ if escaped => escaped = false,
            b'\\' if in_string => escaped = true,
            b'"' => in_string = !in_string,
            b',' | b':' if !in_string => return Some(bytes.get(at + 1) == Some(&b' ')),
            _ => {}
        }
    }
    None
}

/// The byte length of the JSON string literal at the start of `text`.
fn string_length(text: &str) -> usize {
    let mut escaped = false;
    for (at, byte) in text.bytes().enumerate().skip(1) {
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return at + 1,
            _ => {}
        }
    }
    text.len()
}

pub(super) fn render_compact(node: &Node, spaced: bool, out: &mut String) {
    let (comma, colon) = if spaced { (", ", ": ") } else { (",", ":") };
    match node {
        Node::Null => out.push_str("null"),
        Node::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
        Node::Number(literal) => out.push_str(literal),
        Node::String(text) => push_string(text, out),
        Node::Array(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push_str(comma);
                }
                render_compact(item, spaced, out);
            }
            out.push(']');
        }
        Node::Object(entries) => {
            out.push('{');
            for (at, (key, value)) in entries.iter().enumerate() {
                if at > 0 {
                    out.push_str(comma);
                }
                push_string(key, out);
                out.push_str(colon);
                render_compact(value, spaced, out);
            }
            out.push('}');
        }
    }
}

/// Append `text` as a JSON string literal, escaped the way `serde_json`
/// escapes it, so rendering a string cannot fail.
fn push_string(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            control if u32::from(control) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", u32::from(control)));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

const INLINE_LIMIT: usize = 100;

/// Multi-line layout for nested containers; short flat values stay on one line.
pub(super) fn render_pretty(node: &Node, indent: &str, out: &mut String) {
    let flat = |node: &Node| match node {
        Node::Array(items) => items.iter().all(|item| !is_container(item)),
        Node::Object(entries) => entries.iter().all(|(_, value)| match value {
            Node::Array(items) => items.iter().all(|item| !is_container(item)),
            value => !is_container(value),
        }),
        _ => true,
    };
    let mut inline = String::new();
    render_compact(node, true, &mut inline);
    if flat(node) && inline.len() <= INLINE_LIMIT || !is_container(node) {
        out.push_str(&inline);
        return;
    }
    let inner = format!("{indent}  ");
    match node {
        Node::Array(items) if !items.is_empty() => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                out.push_str(if at > 0 { ",\n" } else { "\n" });
                out.push_str(&inner);
                render_pretty(item, &inner, out);
            }
            out.push('\n');
            out.push_str(indent);
            out.push(']');
        }
        Node::Object(entries) if !entries.is_empty() => {
            out.push('{');
            for (at, (key, value)) in entries.iter().enumerate() {
                out.push_str(if at > 0 { ",\n" } else { "\n" });
                out.push_str(&inner);
                push_string(key, out);
                out.push_str(": ");
                render_pretty(value, &inner, out);
            }
            out.push('\n');
            out.push_str(indent);
            out.push('}');
        }
        _ => out.push_str(&inline),
    }
}

fn is_container(node: &Node) -> bool {
    matches!(node, Node::Array(_) | Node::Object(_))
}

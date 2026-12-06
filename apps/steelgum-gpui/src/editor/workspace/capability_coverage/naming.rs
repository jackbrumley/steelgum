//! MCP tool names follow the vocabulary in docs/agent-interface.md's Tool
//! naming section: a verb from its Verbs table, then a noun that is an
//! `IdKind` or a word from its Nouns table. The document owns the words;
//! this test reads them, and fails on a word no tool uses.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use steelgum::references::IdKind;

use super::exemptions::NAMING_EXEMPTIONS;
use super::{Registries, agent_interface, exemption, section_rows};

const TOOL_PREFIX: &str = "steelgum_";
/// Claude Code names a tool `mcp__<server>__<tool>`, within 64 characters.
const CLIENT_PREFIX: &str = "mcp__steelgum__";
const CLIENT_NAME_LIMIT: usize = 64;

/// The words of one vocabulary table: each word and its meaning.
struct Vocabulary {
    words: BTreeMap<String, String>,
}

impl Vocabulary {
    /// Read a `| Word | Meaning | Approved |` table. Every row needs a
    /// meaning and an approval date.
    fn read(document: &str, heading: &str, problems: &mut Vec<String>) -> Self {
        let mut words = BTreeMap::new();
        for row in section_rows(document, heading) {
            let [word, meaning, approved] = row.as_slice() else {
                problems.push(format!(
                    "{heading}: {row:?} is not Word | Meaning | Approved"
                ));
                continue;
            };
            let word = word.trim_matches('`');
            if meaning.is_empty() {
                problems.push(format!("{heading}: {word} has no meaning"));
            }
            if !is_date(approved) {
                problems.push(format!(
                    "{heading}: {word} has no approval date (YYYY-MM-DD) in Approved. Adding a word needs Jack's explicit approval."
                ));
            }
            if words
                .insert(word.to_owned(), (*meaning).to_owned())
                .is_some()
            {
                problems.push(format!("{heading}: {word} is listed twice"));
            }
        }
        Self { words }
    }

    /// The listed word `noun` names, singular or plural.
    fn noun<'a>(&'a self, noun: &str) -> Option<&'a str> {
        singular_forms(noun)
            .into_iter()
            .find_map(|word| self.words.get_key_value(&word).map(|(key, _)| key.as_str()))
    }
}

fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// Whether `noun` is an ID kind the identity index registers, singular or
/// with a plural `s`. `IdKind`'s own names decide, so a new kind needs no
/// table row.
fn is_id_kind(noun: &str) -> bool {
    singular_forms(noun)
        .into_iter()
        .any(|word| serde_json::from_value::<IdKind>(json!(word)).is_ok())
}

/// `noun` and the singulars its plural ending allows: `materials` gives
/// `material`, `capabilities` gives `capability`.
fn singular_forms(noun: &str) -> Vec<String> {
    let mut forms = vec![noun.to_owned()];
    forms.extend(noun.strip_suffix('s').map(str::to_owned));
    forms.extend(noun.strip_suffix("ies").map(|stem| format!("{stem}y")));
    forms
}

/// What a tool name says: its verb, if it starts with one, and its noun.
struct Name<'a> {
    verb: Option<&'a str>,
    noun: String,
}

fn split<'a>(words: &[&'a str], verbs: &Vocabulary) -> Name<'a> {
    match words.split_first() {
        Some((first, rest)) if verbs.words.contains_key(*first) => Name {
            verb: Some(first),
            noun: rest.join("_"),
        },
        _ => Name {
            verb: None,
            noun: words.join("_"),
        },
    }
}

#[test]
fn mcp_tool_names_follow_the_convention() {
    let registries = Registries::load();
    let document = agent_interface();
    let mut problems = Vec::new();
    let verbs = Vocabulary::read(&document, "### Verbs", &mut problems);
    let nouns = Vocabulary::read(&document, "### Nouns", &mut problems);
    let not_verbs: BTreeSet<String> = section_rows(&document, "### Not verbs")
        .into_iter()
        .filter_map(|row| Some(row.first()?.trim_matches('`').to_owned()))
        .collect();
    let mut used_verbs = BTreeSet::new();
    let mut used_nouns = BTreeSet::new();
    let mut exempted = BTreeSet::new();
    for (name, definition) in &registries.tools {
        let Some(words) = name.strip_prefix(TOOL_PREFIX) else {
            problems.push(format!("{name} does not start with {TOOL_PREFIX}"));
            continue;
        };
        let words: Vec<&str> = words.split('_').collect();
        if words
            .iter()
            .any(|word| word.is_empty() || !word.chars().all(|ch| ch.is_ascii_lowercase()))
        {
            problems.push(format!("{name} is not lower-case words joined by _"));
        }
        if CLIENT_PREFIX.len() + name.len() > CLIENT_NAME_LIMIT {
            problems.push(format!(
                "{CLIENT_PREFIX}{name} is over {CLIENT_NAME_LIMIT} characters"
            ));
        }
        if not_verbs.contains(words[0]) {
            problems.push(format!(
                "{name} starts with {:?}, a word Tool naming's Not verbs table refuses",
                words[0]
            ));
        }
        let parts = split(&words, &verbs);
        used_verbs.extend(parts.verb);
        if !parts.noun.is_empty() {
            match nouns.noun(&parts.noun) {
                Some(listed) => {
                    used_nouns.insert(listed.to_owned());
                }
                None if is_id_kind(&parts.noun) => {}
                None => problems.push(format!(
                    "{name}: {:?} is neither an IdKind nor a noun in Tool naming's Nouns table. Adding a noun needs Jack's approval.",
                    parts.noun
                )),
            }
        }
        let read_only = definition["annotations"]["readOnlyHint"] == Value::Bool(true);
        if !read_only && parts.verb.is_none() {
            if exemption(NAMING_EXEMPTIONS, name).is_some() {
                exempted.insert(name.as_str());
            } else {
                problems.push(format!(
                    "{name} changes something, so it starts with a verb from Tool naming's Verbs table, or sets readOnlyHint when it only reads"
                ));
            }
        }
    }
    for verb in verbs.words.keys() {
        if !used_verbs.contains(verb.as_str()) {
            problems.push(format!(
                "No tool uses the verb {verb}; remove it from Tool naming's Verbs table"
            ));
        }
    }
    for noun in nouns.words.keys() {
        if !used_nouns.contains(noun) {
            problems.push(format!(
                "No tool uses the noun {noun}; remove it from Tool naming's Nouns table"
            ));
        }
        if is_id_kind(noun) {
            problems.push(format!(
                "{noun} is an IdKind; remove it from Tool naming's Nouns table"
            ));
        }
    }
    for word in &not_verbs {
        if verbs.words.contains_key(word) || nouns.words.contains_key(word) {
            problems.push(format!("{word} is both refused and listed in Tool naming"));
        }
    }
    for exemption in NAMING_EXEMPTIONS {
        if !exempted.contains(exemption.id) {
            problems.push(format!(
                "{} no longer needs its NAMING_EXEMPTIONS entry",
                exemption.id
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn names_split_into_a_verb_and_a_noun() {
    let mut problems = Vec::new();
    let verbs = Vocabulary::read(
        "\n### Verbs\n\n| Verb | Meaning | Approved |\n| --- | --- | --- |\n| `edit` | Change data | 2026-12-04 |\n",
        "### Verbs",
        &mut problems,
    );
    assert!(problems.is_empty(), "{problems:?}");
    let edit = split(&["edit", "data", "document"], &verbs);
    assert_eq!(
        (edit.verb, edit.noun.as_str()),
        (Some("edit"), "data_document")
    );
    let read = split(&["materials"], &verbs);
    assert_eq!((read.verb, read.noun.as_str()), (None, "materials"));
    assert!(is_id_kind("materials") && is_id_kind("input_action"));
    assert!(!is_id_kind("skeleton"));
    assert_eq!(singular_forms("capabilities")[2], "capability");
    assert!(is_date("2026-12-04") && !is_date("") && !is_date("soon"));

    Vocabulary::read(
        "\n### Verbs\n\n| Verb | Meaning | Approved |\n| --- | --- | --- |\n| `make` | Make things |  |\n",
        "### Verbs",
        &mut problems,
    );
    assert!(problems[0].contains("no approval date"), "{problems:?}");
}

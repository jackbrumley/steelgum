//! Capability coverage: every Steelgum operation is reachable from MCP and
//! from a human surface (an editor command or a command line), and every
//! surface runs an operation or says why it does not.
//!
//! The test reads the real registries: the MCP worker's tool list and the
//! supervisor's own tool, the editor command table, the `steelgum` command
//! table and the `steelgum --live` parser. `cargo dev` keeps its dispatch in
//! `tools/steelgum-dev/src/main.rs`, a binary this crate cannot link, so its
//! commands come from the usage text it prints.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::path::Path;

use serde_json::Value;

use super::commands;
use crate::{cli, live_bridge, mcp_supervisor};

mod table;

use table::{
    Exemption, MISSING_SURFACES, NAMING_EXEMPTIONS, OPERATIONS, SURFACES_WITHOUT_OPERATION,
    SYNONYMS, VERBS,
};

const TOOL_PREFIX: &str = "steelgum_";
/// Claude Code names a tool `mcp__<server>__<tool>`, within 64 characters.
const CLIENT_PREFIX: &str = "mcp__steelgum__";
const CLIENT_NAME_LIMIT: usize = 64;

struct Registries {
    tools: BTreeMap<String, Value>,
    editor: BTreeSet<&'static str>,
    /// Top-level command lines: `steelgum --FLAG` and `cargo dev [COMMAND]`.
    cli: BTreeSet<String>,
}

impl Registries {
    fn load() -> Self {
        let mut tools = BTreeMap::new();
        let definitions = live_bridge::tool_definitions()
            .into_iter()
            .chain([mcp_supervisor::server_tool_definition()]);
        for definition in definitions {
            let name = definition["name"]
                .as_str()
                .expect("every tool has a name")
                .to_owned();
            assert!(
                tools.insert(name.clone(), definition).is_none(),
                "{name} is listed twice"
            );
        }
        let editor = commands::all().iter().map(|command| command.id).collect();
        let cli = cli::COMMANDS
            .iter()
            .map(|command| format!("steelgum {}", command.name()))
            .chain(cargo_dev_commands())
            .collect();
        Self { tools, editor, cli }
    }

    /// The registry entry a mapped command line runs. A `steelgum --live`
    /// line must parse with the live parser; any other line is an entry.
    fn cli_entry(&self, line: &str) -> Option<String> {
        if let Some(rest) = line.strip_prefix("steelgum --live ") {
            let arguments: Vec<OsString> = rest.split(' ').map(OsString::from).collect();
            let parses = matches!(live_bridge::parse_cli(&arguments), Ok(Some(_)));
            return parses.then(|| "steelgum --live".to_owned());
        }
        self.cli.contains(line).then(|| line.to_owned())
    }
}

/// `cargo dev` commands from the usage text in `tools/steelgum-dev/src`.
/// Each usage line reads `cargo dev COMMAND ...`, where a leading `[A | B]`
/// lists alternatives and an upper-case placeholder means no command.
fn cargo_dev_commands() -> BTreeSet<String> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/steelgum-dev/src");
    let mut commands = BTreeSet::new();
    let entries = std::fs::read_dir(&folder)
        .unwrap_or_else(|error| panic!("Could not read {}: {error}", folder.display()));
    for entry in entries {
        let path = entry.expect("a readable folder entry").path();
        if path.extension().is_none_or(|extension| extension != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("Could not read {}: {error}", path.display()));
        for line in text.lines() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if let Some((_, usage)) = line.split_once("cargo dev ") {
                commands.extend(usage_commands(usage));
            }
        }
    }
    assert!(
        !commands.is_empty(),
        "No `cargo dev` usage lines found in {}",
        folder.display()
    );
    commands
}

fn usage_commands(usage: &str) -> Vec<String> {
    let usage = usage.trim();
    let alternatives: Vec<&str> = match usage.strip_prefix('[') {
        Some(inner) => {
            let mut depth = 0;
            let mut parts = Vec::new();
            let mut start = 0;
            for (index, character) in inner.char_indices() {
                match character {
                    '[' => depth += 1,
                    ']' if depth == 0 => {
                        parts.push(&inner[start..index]);
                        break;
                    }
                    ']' => depth -= 1,
                    '|' if depth == 0 => {
                        parts.push(&inner[start..index]);
                        start = index + 1;
                    }
                    _ => {}
                }
            }
            parts
        }
        None => vec![usage],
    };
    alternatives
        .into_iter()
        .filter_map(|alternative| alternative.split_whitespace().next())
        .map(|word| {
            let word = word.trim_matches(|character| matches!(character, '[' | ']' | '"' | ';'));
            if word.chars().any(|character| character.is_ascii_lowercase()) {
                format!("cargo dev {word}")
            } else {
                "cargo dev".to_owned()
            }
        })
        .collect()
}

fn exemption<'a>(list: &'a [Exemption], id: &str) -> Option<&'a Exemption> {
    list.iter().find(|exemption| exemption.id == id)
}

/// Every surface an operation names, as registry entries.
fn mapped_surfaces(registries: &Registries) -> BTreeSet<String> {
    let mut mapped = BTreeSet::new();
    for operation in OPERATIONS {
        mapped.extend(operation.mcp.iter().map(|tool| (*tool).to_owned()));
        mapped.extend(operation.editor.iter().map(|id| (*id).to_owned()));
        mapped.extend(
            operation
                .cli
                .iter()
                .filter_map(|line| registries.cli_entry(line)),
        );
    }
    mapped
}

#[test]
fn usage_lines_give_cargo_dev_commands() {
    assert_eq!(
        usage_commands("[--build-only | WORKTREE [SCENE]]\";"),
        ["cargo dev --build-only", "cargo dev"]
    );
    assert_eq!(
        usage_commands("verify-game GAME [--json]"),
        ["cargo dev verify-game"]
    );
    assert_eq!(
        usage_commands("--playtest WORKTREE ROUTE [--release]\";"),
        ["cargo dev --playtest"]
    );
}

#[test]
fn every_operation_names_real_surfaces() {
    let registries = Registries::load();
    let mut ids = BTreeSet::new();
    let mut problems = Vec::new();
    for operation in OPERATIONS {
        if !ids.insert(operation.id) {
            problems.push(format!("{} is listed twice", operation.id));
        }
        assert!(
            !operation.owner.is_empty(),
            "{} names no owner",
            operation.id
        );
        for tool in operation.mcp {
            if !registries.tools.contains_key(*tool) {
                problems.push(format!("{}: no MCP tool {tool}", operation.id));
            }
        }
        for id in operation.editor {
            if !registries.editor.contains(id) {
                problems.push(format!("{}: no editor command {id}", operation.id));
            }
        }
        for line in operation.cli {
            if registries.cli_entry(line).is_none() {
                problems.push(format!("{}: no command line {line:?}", operation.id));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_surface_runs_an_operation_or_says_why_not() {
    let registries = Registries::load();
    let mapped = mapped_surfaces(&registries);
    let surfaces = registries
        .tools
        .keys()
        .cloned()
        .chain(registries.editor.iter().map(|id| (*id).to_owned()))
        .chain(registries.cli.iter().cloned());
    let mut problems = Vec::new();
    for surface in surfaces {
        let exempt = exemption(SURFACES_WITHOUT_OPERATION, &surface);
        match (mapped.contains(&surface), exempt) {
            (false, None) => problems.push(format!(
                "{surface} runs no listed operation. Add it to an operation in table.rs, or to SURFACES_WITHOUT_OPERATION with the reason."
            )),
            (true, Some(_)) => problems.push(format!(
                "{surface} runs an operation, so its SURFACES_WITHOUT_OPERATION entry is stale"
            )),
            _ => {}
        }
    }
    let all: BTreeSet<String> = registries
        .tools
        .keys()
        .cloned()
        .chain(registries.editor.iter().map(|id| (*id).to_owned()))
        .chain(registries.cli.iter().cloned())
        .collect();
    for exemption in SURFACES_WITHOUT_OPERATION {
        assert!(
            !exemption.reason.is_empty(),
            "{} has no reason",
            exemption.id
        );
        if !all.contains(exemption.id) {
            problems.push(format!(
                "{} is exempt but is no longer an MCP tool, editor command or command line",
                exemption.id
            ));
        }
    }
    eprintln!(
        "Capability coverage: {} MCP tools, {} editor commands, {} command lines, {} operations ({} with a recorded exemption), {} surfaces without an operation",
        registries.tools.len(),
        registries.editor.len(),
        registries.cli.len(),
        OPERATIONS.len(),
        MISSING_SURFACES.len(),
        SURFACES_WITHOUT_OPERATION.len(),
    );
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_operation_reaches_mcp_and_a_person_or_records_why_not() {
    let mut problems = Vec::new();
    for operation in OPERATIONS {
        let complete =
            !operation.mcp.is_empty() && !(operation.editor.is_empty() && operation.cli.is_empty());
        match (complete, exemption(MISSING_SURFACES, operation.id)) {
            (false, None) => problems.push(format!(
                "{} lacks {}. Add the surface, or a MISSING_SURFACES entry starting \"Gap:\" with a Tool requests row in docs/agent-interface.md.",
                operation.id,
                if operation.mcp.is_empty() {
                    "an MCP tool"
                } else {
                    "an editor command or command line"
                }
            )),
            (true, Some(_)) => problems.push(format!(
                "{} now has an MCP tool and a human surface, so its MISSING_SURFACES entry is stale",
                operation.id
            )),
            _ => {}
        }
    }
    for exemption in MISSING_SURFACES {
        assert!(
            !exemption.reason.is_empty(),
            "{} has no reason",
            exemption.id
        );
        if !OPERATIONS
            .iter()
            .any(|operation| operation.id == exemption.id)
        {
            problems.push(format!(
                "{} is exempt but is not an operation",
                exemption.id
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The rows of a Markdown table under `heading`, as their cells.
fn section_rows<'a>(document: &'a str, heading: &str) -> Vec<Vec<&'a str>> {
    let start = document
        .find(&format!("\n{heading}\n"))
        .unwrap_or_else(|| panic!("docs/agent-interface.md has no {heading:?} section"));
    let section = &document[start + heading.len() + 2..];
    let end = section.find("\n## ").unwrap_or(section.len());
    section[..end]
        .lines()
        .filter(|line| line.starts_with('|'))
        .skip(2)
        .map(|line| line.trim_matches('|').split(" | ").map(str::trim).collect())
        .collect()
}

fn agent_interface() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/agent-interface.md");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("Could not read {}: {error}", path.display()))
}

#[test]
fn every_gap_has_a_tool_request() {
    let document = agent_interface();
    let requests = section_rows(&document, "## Tool requests");
    let mut problems = Vec::new();
    for gap in MISSING_SURFACES
        .iter()
        .filter(|exemption| exemption.reason.starts_with("Gap: "))
    {
        let anchor = format!("`{}`", gap.id);
        if !requests.iter().flatten().any(|cell| cell.contains(&anchor)) {
            problems.push(format!(
                "No Tool requests row in docs/agent-interface.md names {anchor}: {}",
                gap.reason
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn every_mcp_tool_is_documented() {
    let registries = Registries::load();
    let document = agent_interface();
    let documented: BTreeSet<String> = section_rows(&document, "## Available tools")
        .into_iter()
        .filter_map(|row| Some(row.first()?.trim_matches('`').to_owned()))
        .collect();
    let listed: BTreeSet<String> = registries.tools.keys().cloned().collect();
    let undocumented: Vec<_> = listed.difference(&documented).collect();
    let stale: Vec<_> = documented.difference(&listed).collect();
    assert!(
        undocumented.is_empty() && stale.is_empty(),
        "Available tools in docs/agent-interface.md: missing {undocumented:?}, not tools {stale:?}"
    );
}

#[test]
fn mcp_tool_names_follow_the_convention() {
    let registries = Registries::load();
    let verbs: BTreeSet<&str> = VERBS.iter().map(|(verb, _)| *verb).collect();
    let mut problems = Vec::new();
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
        if SYNONYMS.contains(&words[0]) {
            problems.push(format!(
                "{name} starts with {:?}, a synonym of a verb in VERBS or of a bare noun read tool",
                words[0]
            ));
        }
        let read_only = definition["annotations"]["readOnlyHint"] == Value::Bool(true);
        if !read_only && !verbs.contains(words[0]) {
            if exemption(NAMING_EXEMPTIONS, name).is_some() {
                exempted.insert(name.as_str());
            } else {
                problems.push(format!(
                    "{name} changes something, so it starts with a verb from VERBS, or sets readOnlyHint when it only reads"
                ));
            }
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

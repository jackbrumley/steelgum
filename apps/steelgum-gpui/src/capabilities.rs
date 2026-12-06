//! The capability index: what an agent or a person can do through
//! Steelgum, one entry per operation, with the MCP tools, editor commands
//! and command lines that run it, what it does, and the document kinds and
//! asset types it handles.
//!
//! It is generated, never hand-written: the operation table in
//! [`table`] names the surfaces, and each surface's description comes from
//! its own registry (the MCP tool list, the editor command table and the
//! `steelgum` command table). The capability coverage test keeps the table
//! and the registries in step. `steelgum_list_capabilities` and
//! `steelgum --list-capabilities` serve it.

use std::collections::BTreeMap;
use std::ffi::OsString;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::assets::AssetType;

pub(crate) mod table;

use table::{Action, Kinds, OPERATIONS, Operation};

pub(crate) const TOOL: &str = "steelgum_list_capabilities";
pub(crate) const CLI_FLAG: &str = "--list-capabilities";
pub(crate) const USAGE: &str = "steelgum --list-capabilities [--kind KIND_ID] [--asset-type model|texture|audio] [--text WORDS]";

/// Which operations to list. Every filter given must match.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Filter {
    /// A document kind ID, such as `steelgum.surface-materials`.
    kind: Option<String>,
    asset_type: Option<String>,
    /// Words that must all appear in the entry, in any case.
    text: Option<String>,
}

/// The registries' descriptions of each surface.
struct Surfaces {
    tools: BTreeMap<String, String>,
    commands: BTreeMap<&'static str, &'static str>,
    lines: BTreeMap<String, &'static str>,
}

impl Surfaces {
    fn load() -> Self {
        let tools = crate::live_bridge::tool_definitions()
            .into_iter()
            .chain([crate::mcp_supervisor::server_tool_definition()])
            .filter_map(|tool| {
                Some((
                    tool["name"].as_str()?.to_owned(),
                    tool["description"].as_str()?.to_owned(),
                ))
            })
            .collect();
        let lines = crate::cli::COMMANDS
            .iter()
            .filter_map(|command| Some((format!("steelgum {}", command.name()), command.usage()?)))
            .collect();
        Self {
            tools,
            commands: crate::editor::command_titles().into_iter().collect(),
            lines,
        }
    }

    fn entry(&self, operation: &Operation, engine_kinds: &[String]) -> Value {
        let kinds: Vec<&str> = match operation.kinds {
            Kinds::None => Vec::new(),
            Kinds::Listed(kinds) => kinds.iter().map(|kind| kind.as_str()).collect(),
            Kinds::Every => engine_kinds.iter().map(String::as_str).collect(),
        };
        let usage = |line: &str| {
            self.lines
                .iter()
                .find(|(name, _)| line == name.as_str() || line.starts_with(&format!("{name} ")))
                .map(|(_, usage)| *usage)
        };
        json!({
            "id": operation.id,
            "does": operation.action,
            "owner": operation.owner,
            "document_kinds": kinds,
            "every_document_kind": operation.kinds == Kinds::Every,
            "asset_types": operation.asset_types.iter().map(|kind| kind.id()).collect::<Vec<_>>(),
            "mcp": operation.mcp.iter().map(|name| json!({
                "tool": name,
                "description": self.tools.get(*name),
            })).collect::<Vec<_>>(),
            "editor": operation.editor.iter().map(|id| json!({
                "command": id,
                "title": self.commands.get(id),
            })).collect::<Vec<_>>(),
            "cli": operation.cli.iter().map(|line| json!({
                "line": line,
                "usage": usage(line),
            })).collect::<Vec<_>>(),
        })
    }
}

/// The engine's registered document kinds, by ID.
fn engine_kinds() -> Result<Vec<String>> {
    Ok(steelgum::kinds::engine()?
        .iter()
        .map(|kind| kind.id().to_owned())
        .collect())
}

/// Every operation that matches `filter`, generated from the registries.
pub(crate) fn index(filter: &Filter) -> Result<Value> {
    let asset_type = filter
        .asset_type
        .as_deref()
        .map(|id| {
            AssetType::from_id(id).with_context(|| {
                let known: Vec<_> = AssetType::ALL.iter().map(|kind| kind.id()).collect();
                format!("{id} is not an asset type: use {}", known.join(", "))
            })
        })
        .transpose()?;
    let engine_kinds = engine_kinds()?;
    let words: Vec<String> = filter
        .text
        .iter()
        .flat_map(|text| text.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    let surfaces = Surfaces::load();
    let operations: Vec<Value> = OPERATIONS
        .iter()
        .filter(|operation| match (&filter.kind, operation.kinds) {
            (None, _) => true,
            (Some(_), Kinds::Every) => true,
            (Some(kind), Kinds::Listed(kinds)) => {
                kinds.iter().any(|listed| listed.as_str() == kind)
            }
            (Some(_), Kinds::None) => false,
        })
        .filter(|operation| asset_type.is_none_or(|kind| operation.asset_types.contains(&kind)))
        .map(|operation| surfaces.entry(operation, &engine_kinds))
        .filter(|entry| {
            let text = entry.to_string().to_lowercase();
            words.iter().all(|word| text.contains(word.as_str()))
        })
        .collect();
    Ok(json!({
        "count": operations.len(),
        "operations": operations,
        "document_kinds": engine_kinds,
        "asset_types": AssetType::ALL.iter().map(|kind| kind.id()).collect::<Vec<_>>(),
        "actions": [
            Action::Reads, Action::Authors, Action::Imports, Action::Generates,
            Action::Renders, Action::Verifies, Action::Runs,
        ],
    }))
}

/// The MCP tool.
pub(crate) fn call(arguments: Value) -> Result<Value> {
    index(&serde_json::from_value(arguments)?)
}

/// `steelgum --list-capabilities ...`, printing JSON.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let mut filter = Filter::default();
    let mut arguments = arguments.iter();
    let value = |value: Option<&OsString>, name: &str| -> Result<String> {
        value
            .and_then(|value| value.to_str())
            .map(str::to_owned)
            .with_context(|| format!("{name} takes a UTF-8 value. Usage: {USAGE}"))
    };
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--help" | "-h") => {
                println!("Usage: {USAGE}");
                return Ok(());
            }
            Some("--kind") => filter.kind = Some(value(arguments.next(), "--kind")?),
            Some("--asset-type") => {
                filter.asset_type = Some(value(arguments.next(), "--asset-type")?);
            }
            Some("--text") => filter.text = Some(value(arguments.next(), "--text")?),
            _ => bail!("Unknown argument {}. Usage: {USAGE}", argument.display()),
        }
    }
    println!("{}", serde_json::to_string_pretty(&index(&filter)?)?);
    Ok(())
}

pub(crate) fn definition() -> Value {
    json!({
        "name": TOOL,
        "description": "List what an agent can do through Steelgum: every operation with the MCP tools, editor commands and command lines that run it, what it does (reads, authors, imports, generates, renders, verifies or runs), and the document kinds and asset types it handles. Generated from the registries, so it is never out of date. Filter by kind (a document kind ID; operations that handle every kind match any kind), asset_type (model, texture or audio) and text (words that must all appear).",
        "inputSchema": {
            "type": "object", "additionalProperties": false,
            "properties": {
                "kind": {"type": "string", "minLength": 1, "description": "A document kind ID, such as steelgum.surface-materials."},
                "asset_type": {"type": "string", "enum": AssetType::ALL.iter().map(|kind| kind.id()).collect::<Vec<_>>()},
                "text": {"type": "string", "minLength": 1, "description": "Words that must all appear in an entry, in any case."}
            }
        },
        "annotations": {"readOnlyHint": true, "openWorldHint": false},
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(filter: Value) -> Vec<String> {
        let index = call(filter).unwrap();
        index["operations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["id"].as_str().unwrap().to_owned())
            .collect()
    }

    #[test]
    fn filters_by_kind_asset_type_and_text() {
        let all = listed(json!({}));
        assert_eq!(all.len(), OPERATIONS.len());
        let materials = listed(json!({"kind": "steelgum.surface-materials"}));
        assert!(materials.contains(&"materials.edit".to_owned()));
        assert!(
            materials.contains(&"document.edit".to_owned()),
            "every kind matches"
        );
        assert!(!materials.contains(&"asset.inspect".to_owned()));
        let audio = listed(json!({"asset_type": "audio"}));
        assert!(audio.contains(&"asset.import".to_owned()));
        assert!(!audio.contains(&"asset.inspect".to_owned()));
        assert_eq!(
            listed(json!({"text": "IMPORT texture_set"})),
            ["asset.import"]
        );
        assert!(call(json!({"asset_type": "video"})).is_err());
        assert!(call(json!({"colour": "red"})).is_err());
    }

    #[test]
    fn entries_carry_the_registries_descriptions() {
        let index = call(json!({"text": "asset.import"})).unwrap();
        let entry = &index["operations"][0];
        assert_eq!(entry["does"], "imports");
        assert_eq!(entry["asset_types"], json!(["model", "texture", "audio"]));
        assert_eq!(entry["mcp"][0]["tool"], crate::asset_import::TOOL);
        assert!(
            entry["mcp"][0]["description"]
                .as_str()
                .is_some_and(|text| text.contains("provenance"))
        );
        assert_eq!(entry["editor"][0]["title"], "Import Asset");
        assert_eq!(entry["cli"][0]["usage"], crate::asset_import::USAGE);
    }
}

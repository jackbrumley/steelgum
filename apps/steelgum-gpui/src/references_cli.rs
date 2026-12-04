//! `steelgum --find-references` and `steelgum --rename-id`: the reference
//! search and safe rename from a shell, printing the same JSON as the MCP
//! tools `steelgum_find_references` and `steelgum_rename_id`.

use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context as _, Result, bail};
use serde_json::{Value, json};
use steelgum::references::{IdKind, Query, RenameRequest};

use crate::live_bridge::reference_tools;

pub(crate) const FIND_FLAG: &str = "--find-references";
pub(crate) const RENAME_FLAG: &str = "--rename-id";
const FIND_USAGE: &str =
    "Usage: steelgum --find-references [--project PATH] [--kind KIND] [--scene PATH] ID";
const RENAME_USAGE: &str = "Usage: steelgum --rename-id [--project PATH] [--scene PATH] [--dry-run] object|material FROM TO";

/// Run a reference command, or return `None` when the arguments name another command.
pub(crate) fn run(arguments: &[OsString]) -> Option<Result<()>> {
    let (command, rest) = arguments.split_first()?;
    let result = if command == FIND_FLAG {
        find(rest)
    } else if command == RENAME_FLAG {
        rename(rest)
    } else {
        return None;
    };
    Some(result.and_then(|value| {
        println!("{}", serde_json::to_string_pretty(&value)?);
        Ok(())
    }))
}

/// Options shared by both commands, and the positional arguments left over.
#[derive(Debug, Default)]
struct Options {
    project: Option<PathBuf>,
    scene: Option<PathBuf>,
    kind: Option<String>,
    dry_run: bool,
    positional: Vec<String>,
}

fn options(arguments: &[OsString], usage: &str, allowed: &[&str]) -> Result<Options> {
    let mut parsed = Options::default();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let text = argument
            .to_str()
            .with_context(|| format!("Arguments must be UTF-8\n{usage}"))?;
        let mut value = || -> Result<String> {
            arguments
                .next()
                .and_then(|value| value.to_str())
                .map(str::to_owned)
                .with_context(|| format!("{text} needs a value\n{usage}"))
        };
        match text {
            "--help" | "-h" => bail!("{usage}"),
            flag if flag.starts_with("--") && !allowed.contains(&flag) => {
                bail!("Unknown option {flag}\n{usage}")
            }
            "--project" => parsed.project = Some(value()?.into()),
            "--scene" => parsed.scene = Some(value()?.into()),
            "--kind" => parsed.kind = Some(value()?),
            "--dry-run" => parsed.dry_run = true,
            _ => parsed.positional.push(text.to_owned()),
        }
    }
    Ok(parsed)
}

impl Options {
    fn root(&self) -> Result<PathBuf> {
        let folder = match &self.project {
            Some(folder) => folder.clone(),
            None => std::env::current_dir().context("Could not read the current folder")?,
        };
        folder
            .canonicalize()
            .with_context(|| format!("Could not open {}", folder.display()))
    }
}

fn kind(text: &str) -> Result<IdKind> {
    serde_json::from_value(json!(text)).with_context(|| format!("Unknown ID kind {text:?}"))
}

fn find(arguments: &[OsString]) -> Result<Value> {
    let options = options(arguments, FIND_USAGE, &["--project", "--kind", "--scene"])?;
    let [id] = options.positional.as_slice() else {
        bail!("{FIND_USAGE}");
    };
    let query = Query {
        id: id.clone(),
        kind: options.kind.as_deref().map(kind).transpose()?,
        scene: options.scene.clone(),
    };
    reference_tools::find(&options.root()?, &query)
}

fn rename(arguments: &[OsString]) -> Result<Value> {
    let options = options(
        arguments,
        RENAME_USAGE,
        &["--project", "--scene", "--dry-run"],
    )?;
    let [id_kind, from, to] = options.positional.as_slice() else {
        bail!("{RENAME_USAGE}");
    };
    let request = RenameRequest {
        kind: kind(id_kind)?,
        scene: options.scene.clone(),
        from: from.clone(),
        to: to.clone(),
        expected: Default::default(),
        dry_run: options.dry_run,
        allow_code_references: false,
    };
    reference_tools::rename(&options.root()?, &request)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(text: &[&str]) -> Vec<OsString> {
        text.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_options_and_rejects_unknown_ones() {
        let parsed = options(
            &arguments(&["--scene", "scenes/a.json", "--kind", "object", "door"]),
            FIND_USAGE,
            &["--kind", "--scene"],
        )
        .unwrap();
        assert_eq!(parsed.scene, Some(PathBuf::from("scenes/a.json")));
        assert_eq!(parsed.positional, ["door"]);
        assert_eq!(
            kind(parsed.kind.as_deref().unwrap()).unwrap(),
            IdKind::Object
        );

        let unknown = options(&arguments(&["--dry-run", "door"]), FIND_USAGE, &["--kind"]);
        assert!(unknown.unwrap_err().to_string().contains("Unknown option"));
        assert!(kind("doors").is_err());
        assert!(run(&arguments(&["--other"])).is_none());
        assert!(run(&arguments(&[FIND_FLAG])).unwrap().is_err());
    }
}

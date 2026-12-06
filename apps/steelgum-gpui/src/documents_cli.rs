//! `steelgum --edit-document`: create or patch one project JSON document
//! through `steelgum::documents::edit`, the operation `steelgum_edit_document`
//! calls, so a person without an agent gets the same checks, identity
//! minting and stale-revision refusal. It prints readable text, or with
//! `--json` the edit's receipt.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde_json::Value;
use steelgum::documents::{self, DocumentReceipt, IdentityAction};
use steelgum::json_patch::PatchOp;

pub(crate) const EDIT_FLAG: &str = "--edit-document";
pub(crate) const EDIT_USAGE: &str = "steelgum --edit-document [--project PATH] [--sha256 SHA256 | --initial FILE] [--dry-run] [--json] DOCUMENT PATCH.json";

/// The request the command line describes.
struct Request {
    root: PathBuf,
    document: String,
    expected_sha256: Option<String>,
    initial: Option<Value>,
    patch: Vec<PatchOp>,
    dry_run: bool,
    json: bool,
}

/// `steelgum --edit-document`, given the arguments after the flag.
pub(crate) fn run_edit(arguments: &[OsString]) -> Result<()> {
    println!("{}", edit(arguments)?);
    Ok(())
}

fn edit(arguments: &[OsString]) -> Result<String> {
    let request = parse(arguments)?;
    let run = if request.dry_run {
        documents::plan
    } else {
        documents::edit
    };
    let receipt = run(
        &request.root,
        &request.document,
        request.expected_sha256.as_deref(),
        request.initial.as_ref(),
        &request.patch,
    )
    .with_context(|| format!("Could not edit {}", request.document))?;
    if request.json {
        return Ok(serde_json::to_string_pretty(&receipt)?);
    }
    Ok(text(&receipt, request.dry_run))
}

fn parse(arguments: &[OsString]) -> Result<Request> {
    let usage = format!("Usage: {EDIT_USAGE}");
    let mut project = None;
    let mut expected_sha256 = None;
    let mut initial = None;
    let mut dry_run = false;
    let mut json = false;
    let mut positional = Vec::new();
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        let text = argument
            .to_str()
            .with_context(|| format!("Arguments must be UTF-8\n{usage}"))?;
        let mut value = |flag: &str| {
            arguments
                .next()
                .with_context(|| format!("{flag} needs a value\n{usage}"))
        };
        match text {
            "--help" | "-h" => bail!("{usage}"),
            "--project" => project = Some(PathBuf::from(value("--project")?)),
            "--sha256" => {
                let sha = value("--sha256")?
                    .to_str()
                    .context("--sha256 must be text")?;
                expected_sha256 = Some(sha.to_owned());
            }
            "--initial" => initial = Some(PathBuf::from(value("--initial")?)),
            "--dry-run" => dry_run = true,
            "--json" => json = true,
            flag if flag.starts_with("--") => bail!("Unknown option {flag}\n{usage}"),
            other => positional.push(other.to_owned()),
        }
    }
    let [document, patch] = positional.as_slice() else {
        bail!("{usage}");
    };
    if expected_sha256.is_some() && initial.is_some() {
        bail!("--initial creates a document and --sha256 edits one; pass one of them\n{usage}");
    }
    let root = match project {
        Some(folder) => folder,
        None => std::env::current_dir().context("Could not read the current folder")?,
    };
    let root = root
        .canonicalize()
        .with_context(|| format!("Could not open {}", root.display()))?;
    let patch: Vec<PatchOp> = serde_json::from_value(read_json(Path::new(patch))?)
        .with_context(|| format!("{patch} is not a list of patch operations"))?;
    Ok(Request {
        root,
        document: document.clone(),
        expected_sha256,
        initial: initial.as_deref().map(read_json).transpose()?,
        patch,
        dry_run,
        json,
    })
}

fn read_json(path: &Path) -> Result<Value> {
    let bytes =
        std::fs::read(path).with_context(|| format!("Could not read {}", path.display()))?;
    steelgum::json_text::parse_value(&bytes)
        .with_context(|| format!("{} is not valid JSON", path.display()))
}

fn text(receipt: &DocumentReceipt, dry_run: bool) -> String {
    let verb = match (dry_run, receipt.created) {
        (true, true) => "Would create",
        (true, false) => "Would edit",
        (false, true) => "Created",
        (false, false) => "Edited",
    };
    let mut out = format!(
        "{verb} {} ({} values written)\nsha256 {}",
        receipt.path.display(),
        receipt.changed.len(),
        receipt.sha256
    );
    for change in &receipt.identity {
        let action = match change.action() {
            IdentityAction::Minted => "minted",
            IdentityAction::Resolved => "resolved",
        };
        let _ = write!(out, "\n  {action} {} {}", change.id(), change.uuid());
    }
    if dry_run
        && receipt
            .identity
            .iter()
            .any(|change| change.action() == IdentityAction::Minted)
    {
        out.push_str("\nThe minted UUIDs are provisional: a run without --dry-run mints others.");
    }
    if let Some(output) = &receipt.check_output {
        let _ = write!(out, "\nThe game's check said:\n{output}");
    }
    out
}

#[cfg(test)]
#[path = "documents_cli_tests.rs"]
mod tests;

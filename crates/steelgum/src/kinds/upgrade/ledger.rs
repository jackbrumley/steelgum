//! The game ledger in the project upgrade.
//!
//! `steelgum-game-ledger.json` is the kind `steelgum.game-ledger`, whose
//! header, versions and migration steps `scripts/game_ledger_versions.py`
//! owns: the game audit that reads and checks the ledger is Python, so the
//! format stays with it rather than gaining a second owner in Rust.
//!
//! The binary carries that module, so an installed Steelgum upgrades a
//! ledger without a checkout. The upgrade finds Python 3 through the
//! dependency owner ([`crate::dependencies`]), which names the install
//! steps when it is missing, and pipes the module to
//! `PYTHON -I - --upgrade LEDGER` on standard input, never writing it to
//! disk, and the module prints the raised ledger and writes nothing. The
//! result is written in the same batch as every other file.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{Planned, UpgradeError, UpgradedFile};
use crate::dependencies::{self, Context, DependencyId};
use crate::json_text::{Node, Numbers, rewrite};
use steelgum_platform::error_chain::ErrorChain;

/// The ledger's fixed place in a game repository.
pub const LEDGER_FILE: &str = "steelgum-game-ledger.json";
const LEDGER_KIND: &str = "steelgum.game-ledger";
/// The module that owns the ledger's versions, built into the binary.
const VERSIONS_MODULE: &str = include_str!("../../../../../scripts/game_ledger_versions.py");

/// What `game_ledger_versions.py --upgrade` prints.
#[derive(Deserialize)]
struct Raised {
    from: u32,
    to: u32,
    /// Raw, so the module's key order survives.
    ledger: Box<RawValue>,
}

/// The ledger's place in the upgrade.
pub(super) enum LedgerPlan {
    /// The project has no ledger.
    Absent,
    /// The ledger is at the current version.
    Current,
    /// The ledger is older and is raised with the other files.
    Raised(Planned),
}

pub(super) fn plan(root: &Path, dependencies: &Context) -> Result<LedgerPlan, UpgradeError> {
    let path = PathBuf::from(LEDGER_FILE);
    let Some(original) = super::read_optional(root, &path)? else {
        return Ok(LedgerPlan::Absent);
    };
    let raised = run_module(&root.join(&path), dependencies)?;
    if raised.from == raised.to {
        return Ok(LedgerPlan::Current);
    }
    let fail = |reason: String| UpgradeError::Ledger { reason };
    // The module's own key order is the order the new members belong in.
    let order =
        Node::parse(raised.ledger.get()).map_err(|error| fail(ErrorChain(&error).to_string()))?;
    let text = rewrite(&original, &order, Numbers::Exact)
        .map_err(|error| fail(ErrorChain(&error).to_string()))?;
    Ok(LedgerPlan::Raised(Planned {
        file: UpgradedFile {
            path,
            moved_from: None,
            kind: LEDGER_KIND.to_owned(),
            from: raised.from,
            to: raised.to,
            new_uuids: 0,
        },
        original,
        text,
    }))
}

fn run_module(ledger: &Path, dependencies: &Context) -> Result<Raised, UpgradeError> {
    let fail = |reason: String| UpgradeError::Ledger { reason };
    let python = dependencies::locate(DependencyId::Python, dependencies)
        .map_err(|source| UpgradeError::Python { source })?;
    let could_not_run = |error: std::io::Error| UpgradeError::Python {
        source: dependencies::needs_setup(DependencyId::Python, error),
    };
    // `-I` keeps the interpreter from importing anything from the current
    // folder or the environment; `-` reads the module from standard input.
    let mut child = Command::new(&python.path)
        .args(["-I", "-", "--upgrade"])
        .arg(ledger)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(could_not_run)?;
    // Python reads the whole module before it runs, so writing it all
    // first cannot block on the child's output.
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| fail("Python started without standard input".to_owned()))?;
    let written = stdin.write_all(VERSIONS_MODULE.as_bytes());
    drop(stdin);
    let output = child.wait_with_output().map_err(could_not_run)?;
    if !output.status.success() {
        return Err(fail(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    written.map_err(could_not_run)?;
    serde_json::from_slice(&output.stdout).map_err(|error| {
        fail(format!(
            "the ledger module printed no upgrade result: {}",
            ErrorChain(&error)
        ))
    })
}

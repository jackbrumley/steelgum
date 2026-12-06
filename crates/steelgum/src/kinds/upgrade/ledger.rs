//! The game ledger in the project upgrade.
//!
//! `steelgum-game-ledger.json` is the kind `steelgum.game-ledger`, owned by
//! `scripts/game_audit_ledger.py`: the game audit that reads and checks it
//! is a Python tool, so the ledger's format, versions and migration steps
//! stay with it rather than gaining a second owner in Rust. The upgrade
//! runs the script's `--upgrade`, which prints the raised ledger and writes
//! nothing, and writes the result in the same batch as every other file.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{Planned, UpgradeError, UpgradedFile};
use crate::json_text::{Node, Numbers, rewrite};
use steelgum_platform::error_chain::ErrorChain;

/// The ledger's fixed place in a game repository.
pub const LEDGER_FILE: &str = "steelgum-game-ledger.json";
const LEDGER_KIND: &str = "steelgum.game-ledger";
/// The interpreter the script needs, and how to install it.
const PYTHON: &str = "python3";
const PYTHON_INSTALL: &str = "Install Python 3.10 or newer: on Debian and Ubuntu `sudo apt install python3`, on Fedora `sudo dnf install python3`, on Windows `winget install Python.Python.3.12`";

/// What `game_audit_ledger.py --upgrade` prints.
#[derive(Deserialize)]
struct Raised {
    from: u32,
    to: u32,
    /// Raw, so the script's key order survives.
    ledger: Box<RawValue>,
}

/// The ledger's place in the plan, or `None` when the project has no ledger
/// or it is current.
pub(super) fn plan(root: &Path) -> Result<Option<Planned>, UpgradeError> {
    let path = PathBuf::from(LEDGER_FILE);
    let Some(original) = super::read_optional(root, &path)? else {
        return Ok(None);
    };
    let raised = run_script(&root.join(&path))?;
    if raised.from == raised.to {
        return Ok(None);
    }
    let fail = |reason: String| UpgradeError::Ledger { reason };
    // The script's own key order is the order the new members belong in.
    let order =
        Node::parse(raised.ledger.get()).map_err(|error| fail(ErrorChain(&error).to_string()))?;
    let text = rewrite(&original, &order, Numbers::Exact)
        .map_err(|error| fail(ErrorChain(&error).to_string()))?;
    Ok(Some(Planned {
        file: UpgradedFile {
            path,
            kind: LEDGER_KIND.to_owned(),
            from: raised.from,
            to: raised.to,
            new_uuids: 0,
        },
        original,
        text,
    }))
}

fn script() -> Result<PathBuf, UpgradeError> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/game_audit_ledger.py");
    if script.is_file() {
        Ok(script)
    } else {
        Err(UpgradeError::Ledger {
            reason: format!(
                "upgrading it needs {}, which only a Steelgum checkout has. Run the upgrade from the Steelgum checkout this build came from",
                script.display()
            ),
        })
    }
}

fn run_script(ledger: &Path) -> Result<Raised, UpgradeError> {
    let script = script()?;
    let output = Command::new(PYTHON)
        .arg(&script)
        .arg("--upgrade")
        .arg(ledger)
        .output()
        .map_err(|error| UpgradeError::Ledger {
            reason: format!(
                "could not run {PYTHON}: {}. {PYTHON_INSTALL}",
                ErrorChain(&error)
            ),
        })?;
    if !output.status.success() {
        return Err(UpgradeError::Ledger {
            reason: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    serde_json::from_slice(&output.stdout).map_err(|error| UpgradeError::Ledger {
        reason: format!(
            "{} printed no upgrade result: {}",
            script.display(),
            ErrorChain(&error)
        ),
    })
}

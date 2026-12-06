//! The game audit every landing and check runs on each paired game, before
//! the full verification.
//!
//! An engine change can fail a game without breaking its build: a new
//! audit rules version, for one, makes every game's ledger out of date.
//! So land runs the candidate's own `scripts/game_audit.py` (its rules, its
//! ledger versions and its porting plan) on each game's worktree beside the
//! candidate, the game's own branch or the `--with-game` branch. A game
//! that fails refuses the landing with the audit's errors and the fix:
//! correct the ledger on a game branch with the candidate's audit, then land
//! with `--with-game GAME=BRANCH`.

use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;
use steelgum::dependencies::{self, DependencyId};
use steelgum_platform::error_chain::ErrorChain;

use super::flow::Failure;
use super::games::GameCheckout;
use super::repository::PYTHON;

/// The audit script, relative to the candidate.
pub const AUDIT_SCRIPT: &str = "scripts/game_audit.py";

/// One paired game's audit against the candidate.
#[derive(Debug, Clone, PartialEq)]
pub struct GameAudit {
    pub folder: String,
    /// The game branch the audit ran on: its own or the `--with-game` one.
    pub branch: String,
    /// The game's own branch, such as `main`, that a fix must fast-forward from.
    pub own_branch: String,
    pub result: AuditResult,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AuditResult {
    /// `summary` is the audit's one-line total, such as
    /// `Game code: 17,695 lines (3,505 test) · 336 flags · ledger OK`.
    Passed { summary: String },
    /// `problems` are the ledger errors, or the script's own output when it
    /// could not report them.
    Failed {
        summary: String,
        problems: Vec<String>,
    },
}

impl GameAudit {
    pub fn failed(&self) -> bool {
        matches!(self.result, AuditResult::Failed { .. })
    }

    /// One line for a pass; for a failure, the problems and the fix.
    pub fn describe(&self) -> String {
        let game = format!("{} {}", self.folder, self.branch);
        match &self.result {
            AuditResult::Passed { summary } => format!("Game audit {game}: passed. {summary}"),
            AuditResult::Failed { summary, problems } => format!(
                "Game audit {game}: FAILED against this branch's {AUDIT_SCRIPT}. {summary}\n  \
                 {}\n\
                 Fix it on a {folder} branch that fast-forwards from {folder} {own}: check \
                 that branch out, run `python3 {AUDIT_SCRIPT} GAME_CHECKOUT` from this \
                 branch's worktree so the audit uses this branch's rules, apply the fix it \
                 names (after an audit rules change, --rebaseline-rules-changed --reason \
                 \"...\"), commit, then land with --with-game {folder}=GAME_BRANCH.",
                problems.join("\n  "),
                folder = self.folder,
                own = self.own_branch,
            ),
        }
    }
}

/// Run `candidate`'s audit on the game checked out at `game` from `checkout`.
pub fn audit(candidate: &Path, checkout: &GameCheckout, game: &Path) -> Result<GameAudit, Failure> {
    let folder = checkout.game.folder;
    let branch = checkout.branch.as_str();
    steelgum_platform::log::info(format!("Auditing {folder} {branch}…"));
    let output = Command::new(PYTHON)
        .arg(AUDIT_SCRIPT)
        .arg(game)
        .arg("--json")
        .current_dir(candidate)
        .output()
        .map_err(|error| {
            format!(
                "Could not run {AUDIT_SCRIPT} on {folder}: {}",
                ErrorChain(&dependencies::needs_setup(DependencyId::Python, error))
            )
        })?;
    Ok(GameAudit {
        folder: folder.to_owned(),
        branch: branch.to_owned(),
        own_branch: checkout.game.branch.to_owned(),
        result: result(&output)
            .map_err(|problem| format!("{AUDIT_SCRIPT} on {folder}: {problem}"))?,
    })
}

/// Read the audit's `--json` report. The ledger's verdict and the exit
/// status must agree; a script that failed without a report fails with
/// its own output.
fn result(output: &Output) -> Result<AuditResult, String> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let Ok(report) = serde_json::from_str::<Value>(&stdout) else {
        if output.status.success() {
            return Err(format!("passed without a JSON report:\n{stdout}{stderr}"));
        }
        return Ok(AuditResult::Failed {
            summary: format!("The audit stopped ({}).", output.status),
            problems: stderr
                .lines()
                .chain(stdout.lines())
                .filter(|line| !line.trim().is_empty())
                .map(str::to_owned)
                .collect(),
        });
    };
    let summary = report["summary"]
        .as_str()
        .ok_or("its report has no summary")?
        .to_owned();
    let ledger = &report["ledger"];
    let ok = ledger["ok"]
        .as_bool()
        .ok_or("its report has no ledger verdict")?;
    if ok != output.status.success() {
        return Err(format!(
            "its ledger verdict ({ok}) disagrees with its exit status ({})",
            output.status
        ));
    }
    if ok {
        return Ok(AuditResult::Passed { summary });
    }
    let problems = ledger["errors"]
        .as_array()
        .ok_or("its report has no ledger errors")?
        .iter()
        .map(|error| {
            error
                .as_str()
                .map(str::to_owned)
                .ok_or("a ledger error is not text")
        })
        .collect::<Result<_, _>>()?;
    Ok(AuditResult::Failed { summary, problems })
}

#[cfg(test)]
#[path = "game_audit_tests.rs"]
mod tests;

//! Moving a paired game's own branch to the `--with-game` branch once `dev`
//! has moved, so the game's branch never goes red against `dev`.
//!
//! It only ever fast-forwards, to the exact commit that was verified. When
//! the branch is checked out in a worktree, that worktree must have no
//! uncommitted changes to tracked files and takes `git merge --ff-only`;
//! otherwise the branch moves with `git update-ref` from the commit it was
//! checked at. A game that cannot move is reported with the commands that
//! finish the job by hand: `dev` has already moved by then.

use std::path::{Path, PathBuf};

use super::flow::Failure;
use super::games::GameCheckout;
use super::repository::short;
use super::session::{git_output, is_ancestor};

const REMOTE: &str = "origin";

/// What happened to one game's own branch.
#[derive(Debug, Clone, PartialEq)]
pub struct GameAdvance {
    pub folder: String,
    /// The game's own branch, such as `main`.
    pub branch: String,
    /// The `--with-game` branch it moves to.
    pub source: String,
    /// The verified commit.
    pub to: String,
    pub state: Advance,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Advance {
    /// Fast-forwarded locally from `from`.
    Moved { from: String },
    /// Fast-forwarded and pushed to `origin`.
    Pushed { from: String },
    /// Not moved, or not pushed: `problem` says why and `recovery` lists the
    /// commands that finish it.
    Failed {
        problem: String,
        recovery: Vec<String>,
    },
}

impl GameAdvance {
    pub fn failed(&self) -> bool {
        matches!(self.state, Advance::Failed { .. })
    }

    /// One line, or a loud block with the recovery commands.
    pub fn describe(&self) -> String {
        let target = format!("{} {}", self.folder, self.branch);
        let to = short(&self.to);
        match &self.state {
            Advance::Moved { from } => format!(
                "{target}: fast-forwarded {}..{to} ({}); not pushed",
                short(from),
                self.source
            ),
            Advance::Pushed { from } => format!(
                "{target}: fast-forwarded {}..{to} ({}) and pushed to {REMOTE}",
                short(from),
                self.source
            ),
            Advance::Failed { problem, recovery } => format!(
                "GAME NOT UPDATED: dev has moved, but {target} is not at {to} ({}): {problem}\n\
                 Until it is, {target} does not build against dev. Finish it by hand:\n  {}",
                self.source,
                recovery.join("\n  ")
            ),
        }
    }
}

/// Fast-forward the game's own branch to the verified commit.
pub fn advance(checkout: &GameCheckout) -> GameAdvance {
    let state = match move_branch(checkout) {
        Ok(from) => Advance::Moved { from },
        Err(error) => Advance::Failed {
            problem: steelgum_platform::error_chain::ErrorChain(&*error).to_string(),
            recovery: recovery(checkout),
        },
    };
    GameAdvance {
        folder: checkout.game.folder.to_owned(),
        branch: checkout.game.branch.to_owned(),
        source: checkout.branch.clone(),
        to: checkout.commit.clone(),
        state,
    }
}

/// Push a moved branch to `origin`. Other states stay as they are.
pub fn push(checkout: &GameCheckout, advance: GameAdvance) -> GameAdvance {
    let Advance::Moved { from } = &advance.state else {
        return advance;
    };
    let refspec = format!("{}:refs/heads/{}", checkout.commit, checkout.game.branch);
    let state = match git_output(&checkout.main, &["push", "--quiet", REMOTE, &refspec]) {
        Ok(_) => Advance::Pushed { from: from.clone() },
        Err(error) => Advance::Failed {
            problem: format!(
                "moved locally but not pushed: {}",
                steelgum_platform::error_chain::ErrorChain(&*error)
            ),
            recovery: vec![format!(
                "git -C {} push {REMOTE} {}",
                checkout.main.display(),
                checkout.game.branch
            )],
        },
    };
    GameAdvance { state, ..advance }
}

/// Move the branch and return the commit it moved from.
fn move_branch(checkout: &GameCheckout) -> Result<String, Failure> {
    let reference = format!("refs/heads/{}", checkout.game.branch);
    let from = git_output(&checkout.main, &["rev-parse", "--verify", &reference])?;
    if from == checkout.commit {
        return Ok(from);
    }
    if !is_ancestor(&checkout.main, &from, &checkout.commit)? {
        return Err(format!(
            "{} moved to {} since the check, and the verified commit no longer fast-forwards it",
            checkout.game.branch,
            short(&from)
        )
        .into());
    }
    match checked_out_in(&checkout.main, &reference)? {
        Some(worktree) => {
            let changed = git_output(
                &worktree,
                &["status", "--porcelain=v1", "--untracked-files=no"],
            )?;
            if !changed.is_empty() {
                return Err(format!(
                    "{} has uncommitted changes to tracked files in {}",
                    checkout.game.branch,
                    worktree.display()
                )
                .into());
            }
            git_output(
                &worktree,
                &["merge", "--ff-only", "--quiet", &checkout.commit],
            )?;
        }
        None => {
            // The old value makes the update fail if the branch moved since.
            git_output(
                &checkout.main,
                &["update-ref", &reference, &checkout.commit, &from],
            )?;
        }
    }
    Ok(from)
}

/// The worktree that has `reference` checked out, if any.
fn checked_out_in(main: &Path, reference: &str) -> Result<Option<PathBuf>, Failure> {
    let list = git_output(main, &["worktree", "list", "--porcelain"])?;
    let mut current = None;
    for line in list.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            current = Some(PathBuf::from(path));
        } else if line.strip_prefix("branch ") == Some(reference) {
            return Ok(current);
        }
    }
    Ok(None)
}

/// Commands that finish the fast-forward by hand.
fn recovery(checkout: &GameCheckout) -> Vec<String> {
    let reference = format!("refs/heads/{}", checkout.game.branch);
    let directory = match checked_out_in(&checkout.main, &reference) {
        Ok(Some(worktree)) => worktree,
        Ok(None) => checkout.main.clone(),
        Err(error) => {
            steelgum_platform::log::warn(format!(
                "Could not list the worktrees of {}, so the recovery commands use it: {}",
                checkout.main.display(),
                steelgum_platform::error_chain::ErrorChain(&*error)
            ));
            checkout.main.clone()
        }
    };
    let directory = directory.display();
    let branch = checkout.game.branch;
    vec![
        format!("git -C {directory} status   # commit or set aside any changes first"),
        format!("git -C {directory} checkout {branch}"),
        format!("git -C {directory} merge --ff-only {}", checkout.commit),
        format!("git -C {directory} push {REMOTE} {branch}   # if this landing used --push"),
    ]
}

#[cfg(test)]
#[path = "game_advance_tests.rs"]
mod tests;

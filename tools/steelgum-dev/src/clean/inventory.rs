//! The worktrees of a repository and what state each is in.
//!
//! A worktree is **landed** when its work is on `dev`:
//!
//! - its branch has commits of its own and every one has a patch-equivalent
//!   commit on `dev` (`git cherry`), or
//! - its tip is on `dev` and its branch ever moved by a commit, rebase or
//!   merge (its reflog), as after a landing that fast-forwarded `dev` to it, or
//! - its tip's tree equals the tree of a commit on `dev`.
//!
//! A branch with no commits of its own and no such history may have just
//! started, so it is **active**, never landed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::land::flow::Failure;
use crate::land::session::{git_output, is_ancestor};

/// One entry of `git worktree list --porcelain`.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub head: Option<String>,
    /// The branch name without `refs/heads/`, or `None` when detached.
    pub branch: Option<String>,
    /// `Some(reason)` when locked; the reason may be empty.
    pub locked: Option<String>,
    pub prunable: bool,
    pub main: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Main,
    /// Git still records it but its folder is gone.
    Missing,
    Locked(String),
    Dirty {
        changed: usize,
    },
    Detached,
    Active(String),
    Landed(String),
}

impl State {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Missing => "missing",
            Self::Locked(_) => "locked",
            Self::Dirty { .. } => "dirty",
            Self::Detached => "detached",
            Self::Active(_) => "active",
            Self::Landed(_) => "landed",
        }
    }

    /// Why the worktree is kept or removed, in a few words.
    pub fn reason(&self) -> String {
        match self {
            Self::Main => "the main checkout".into(),
            Self::Missing => "its folder is gone; git worktree prune drops the record".into(),
            Self::Locked(reason) if reason.is_empty() => "locked".into(),
            Self::Locked(reason) => format!("locked: {reason}"),
            Self::Dirty { changed } => format!("{changed} uncommitted or untracked file(s)"),
            Self::Detached => "detached HEAD, so no branch says whose work it is".into(),
            Self::Active(reason) | Self::Landed(reason) => reason.clone(),
        }
    }
}

/// Every worktree of the repository whose main checkout is `main`.
pub fn list(main: &Path) -> Result<Vec<Entry>, Failure> {
    let text = git_output(main, &["worktree", "list", "--porcelain"])?;
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            entries.push(Entry {
                path: PathBuf::from(path),
                head: None,
                branch: None,
                locked: None,
                prunable: false,
                main: entries.is_empty(),
            });
            continue;
        }
        let Some(entry) = entries.last_mut() else {
            return Err(format!("git worktree list began with {line:?}").into());
        };
        if let Some(head) = line.strip_prefix("HEAD ") {
            entry.head = Some(head.to_owned());
        } else if let Some(branch) = line.strip_prefix("branch ") {
            entry.branch = Some(branch.trim_start_matches("refs/heads/").to_owned());
        } else if line == "locked" || line.starts_with("locked ") {
            entry.locked = Some(line.trim_start_matches("locked").trim().to_owned());
        } else if line.starts_with("prunable") {
            entry.prunable = true;
        }
    }
    Ok(entries)
}

/// The trees of every commit on `dev`, for the tree-equality rule.
pub struct Dev {
    pub branch: &'static str,
    trees: HashSet<String>,
}

impl Dev {
    pub fn read(main: &Path, branch: &'static str) -> Result<Self, Failure> {
        let trees = git_output(main, &["log", "--format=%T", branch])?
            .lines()
            .map(str::to_owned)
            .collect();
        Ok(Self { branch, trees })
    }
}

pub fn classify(entry: &Entry, main: &Path, dev: &Dev) -> Result<State, Failure> {
    if entry.main {
        return Ok(State::Main);
    }
    if entry.prunable || !entry.path.is_dir() {
        return Ok(State::Missing);
    }
    if let Some(reason) = &entry.locked {
        return Ok(State::Locked(reason.clone()));
    }
    let changed = git_output(&entry.path, &["status", "--porcelain=v1"])?
        .lines()
        .count();
    if changed > 0 {
        return Ok(State::Dirty { changed });
    }
    let Some(branch) = &entry.branch else {
        return Ok(State::Detached);
    };
    branch_state(main, branch, dev)
}

/// Whether `branch`'s work is on `dev`; see the module comment.
pub fn branch_state(main: &Path, branch: &str, dev: &Dev) -> Result<State, Failure> {
    let reference = format!("refs/heads/{branch}");
    let tip = git_output(main, &["rev-parse", &reference])?;
    if is_ancestor(main, &tip, dev.branch)? {
        if moved_by_commits(main, &reference)? {
            return Ok(State::Landed(format!("its commits are on {}", dev.branch)));
        }
        return Ok(State::Active(
            "no commits of its own yet, so it may have just started".into(),
        ));
    }
    let cherry = git_output(main, &["cherry", dev.branch, &tip])?;
    let unlanded = cherry.lines().filter(|line| line.starts_with('+')).count();
    if unlanded == 0 {
        return Ok(State::Landed(format!(
            "every commit has a patch-equivalent commit on {}",
            dev.branch
        )));
    }
    let tree = git_output(main, &["rev-parse", &format!("{tip}^{{tree}}")])?;
    if dev.trees.contains(&tree) {
        return Ok(State::Landed(format!(
            "its files equal a commit on {}",
            dev.branch
        )));
    }
    Ok(State::Active(format!(
        "{unlanded} commit(s) not on {}",
        dev.branch
    )))
}

/// Whether the branch's reflog shows it moved by work, not only creation.
fn moved_by_commits(main: &Path, reference: &str) -> Result<bool, Failure> {
    let output = Command::new("git")
        .args(["reflog", "show", "--format=%gs", reference])
        .current_dir(main)
        .output()?;
    if !output.status.success() {
        // No reflog: nothing records that the branch had work of its own.
        return Ok(false);
    }
    Ok(String::from_utf8_lossy(&output.stdout).lines().any(|line| {
        ["commit", "rebase", "merge", "cherry-pick", "pull", "am"]
            .iter()
            .any(|action| line.starts_with(action))
    }))
}

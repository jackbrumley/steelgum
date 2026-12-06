//! What `cargo dev clean` finds and does: landed worktrees, leftover land
//! and check workspaces, and target folders over the budget.
//!
//! Every decision is a [`Line`]: what was found, its size, and whether it
//! is kept (with the reason), would be removed (a dry run), was removed or
//! could not be.

use std::path::{Path, PathBuf};
use std::thread;

use crate::land::flow::Failure;
use crate::land::process::Processes;
use crate::land::session::{Places, git_output};

use super::in_use::{self, Verdict};
use super::inventory::{self, Dev, Entry, State};
use super::targets::{disk_usage, target_folders, wipe};
use super::workspaces;

/// The largest a single target folder may grow before `--apply` wipes it:
/// 25 GB. The shared sccache rebuilds most of it.
pub const DEFAULT_BUDGET_BYTES: u64 = 25_000_000_000;
/// The branch landed work is measured against.
pub const DEV: &str = "dev";
/// The kind of a line for one target folder over the budget.
pub const TARGET: &str = "target";
/// How many folders are measured at once.
const MEASURING_THREADS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub apply: bool,
    pub budget_bytes: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Keep(String),
    /// Dry run: `--apply` would remove it.
    Remove(String),
    Removed(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// A worktree state, `check`, `landing`, `cache` or `target`.
    pub kind: String,
    pub path: PathBuf,
    pub branch: Option<String>,
    pub bytes: u64,
    pub action: Action,
}

impl Line {
    /// Kept, or not removable after all: its targets still count for the budget.
    pub fn kept(&self) -> bool {
        matches!(self.action, Action::Keep(_) | Action::Failed(_))
    }

    /// Bytes this line frees, or would free in a dry run.
    pub fn freeing(&self) -> u64 {
        match self.action {
            Action::Remove(_) | Action::Removed(_) => self.bytes,
            _ => 0,
        }
    }
}

/// Find and, with `apply`, remove what the rules allow, in the repository
/// whose main checkout is `main`.
pub fn clean(
    main: &Path,
    options: Options,
    processes: &dyn Processes,
) -> Result<Vec<Line>, Failure> {
    let dev = Dev::read(main, DEV)?;
    let places = Places::find(main)?;
    let mut lines = Vec::new();
    let mut kept_roots = vec![main.to_path_buf()];
    let mut missing = false;
    for entry in inventory::list(main)? {
        if workspaces::owns(&places, &entry.path) {
            continue;
        }
        let state = inventory::classify(&entry, main, &dev)?;
        missing |= state == State::Missing;
        let line = worktree_line(main, &entry, &state, options)?;
        if line.kept() && !entry.main && state != State::Missing {
            kept_roots.push(entry.path.clone());
        }
        lines.push(line);
    }
    for line in workspaces::clean(&places, options, processes)? {
        // A workspace kept because a landing or check is using it keeps its
        // target folders too; only the caches answer to the budget.
        if line.kind == workspaces::CACHE {
            kept_roots.push(line.path.clone());
        }
        lines.push(line);
    }
    lines.extend(over_budget(&kept_roots, options)?);
    if missing && options.apply {
        git_output(main, &["worktree", "prune"])?;
    }
    Ok(lines)
}

fn worktree_line(
    main: &Path,
    entry: &Entry,
    state: &State,
    options: Options,
) -> Result<Line, Failure> {
    let bytes = if entry.path.is_dir() {
        measure_all(&target_folders(&entry.path)?)?.iter().sum()
    } else {
        0
    };
    let action = match state {
        State::Landed(reason) => landed_worktree(main, &entry.path, reason, options.apply),
        State::Missing if options.apply => Action::Removed(state.reason()),
        State::Missing => Action::Remove(state.reason()),
        state => Action::Keep(state.reason()),
    };
    Ok(Line {
        kind: state.label().into(),
        path: entry.path.clone(),
        branch: entry.branch.clone(),
        bytes,
        action,
    })
}

/// A landed, clean, unlocked worktree: kept while a running process uses it,
/// else removed with its target folders when `apply` is set.
pub fn landed_worktree(main: &Path, path: &Path, reason: &str, apply: bool) -> Action {
    match in_use::check(path) {
        Verdict::Keep(why) => Action::Keep(why),
        Verdict::Free(note) if apply => {
            remove_worktree(main, path, &in_use::with_note(reason, note))
        }
        Verdict::Free(note) => Action::Remove(in_use::with_note(reason, note)),
    }
}

fn remove_worktree(main: &Path, path: &Path, reason: &str) -> Action {
    let targets = match target_folders(path) {
        Ok(targets) => targets,
        Err(error) => {
            return Action::Failed(format!(
                "could not list its target folders: {}",
                steelgum_platform::error_chain::ErrorChain(&error)
            ));
        }
    };
    for target in targets {
        if let Err(problem) = wipe(&target) {
            return Action::Failed(format!("{}: {problem}", target.display()));
        }
    }
    let text = path.to_string_lossy();
    match git_output(main, &["worktree", "remove", "--force", &text]) {
        Ok(_) => Action::Removed(reason.to_owned()),
        Err(error) => {
            Action::Failed(steelgum_platform::error_chain::ErrorChain(&*error).to_string())
        }
    }
}

/// Every target folder below `roots` larger than the budget, wiped with
/// `apply` unless a running process uses it.
pub fn over_budget(roots: &[PathBuf], options: Options) -> Result<Vec<Line>, Failure> {
    let mut targets = Vec::new();
    for root in roots {
        targets.extend(target_folders(root)?);
    }
    let sizes = measure_all(&targets)?;
    let budget = super::targets::human(options.budget_bytes);
    Ok(targets
        .into_iter()
        .zip(sizes)
        .filter(|(_, bytes)| *bytes > options.budget_bytes)
        .map(|(target, bytes)| {
            let reason = format!("over the {budget} budget");
            let action = match in_use::check(&target) {
                Verdict::Keep(why) => Action::Keep(why),
                Verdict::Free(note) if options.apply => match wipe(&target) {
                    Ok(()) => Action::Removed(in_use::with_note(&reason, note)),
                    Err(problem) => Action::Failed(problem),
                },
                Verdict::Free(note) => Action::Remove(in_use::with_note(&reason, note)),
            };
            Line {
                kind: TARGET.into(),
                path: target,
                branch: None,
                bytes,
                action,
            }
        })
        .collect())
}

/// The disk usage of each folder, measured a few at a time.
pub fn measure_all(folders: &[PathBuf]) -> Result<Vec<u64>, Failure> {
    let chunk = folders.len().div_ceil(MEASURING_THREADS).max(1);
    let measured: Vec<std::io::Result<Vec<u64>>> = thread::scope(|scope| {
        let handles: Vec<_> = folders
            .chunks(chunk)
            .map(|part| scope.spawn(|| part.iter().map(|folder| disk_usage(folder)).collect()))
            .collect();
        handles
            .into_iter()
            .map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| Err(std::io::Error::other("a measuring thread panicked")))
            })
            .collect()
    });
    let mut sizes = Vec::with_capacity(folders.len());
    for part in measured {
        sizes.extend(part?);
    }
    Ok(sizes)
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;

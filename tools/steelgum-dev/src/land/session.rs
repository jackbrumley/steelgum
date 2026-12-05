//! The places one landing or check uses: the main checkout, its own
//! temporary worktree and build cache, and for a landing the lock that keeps
//! landings apart.
//!
//! A landing waits its turn for the lock ([`LandLock`]), then uses the
//! fixed worktree `../steelgum-land`, so Cargo's fingerprints for Steelgum's
//! own crates stay valid from one landing to the next. A check never moves
//! `dev`, so it takes no lock: it gets its own worktree,
//! `../steelgum-checks/BRANCH-PID-N`, and any number run at once beside
//! landings. Each verification still holds one of the machine-wide verify
//! slots that `scripts/verify.py` takes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use steelgum_platform::error_chain::ErrorChain;

use super::claim::Claim;
use super::flow::{Failure, Mode};
use super::lock::{self, LandLock, Wait};
use super::process::Processes;
use super::queue::Queue;
use super::worktree::Worktree;

const LOCK_FILE: &str = "steelgum-land.lock";
const QUEUE_FOLDER: &str = "steelgum-land-queue";

/// Numbers the checks one process opens, so even they never share a folder.
static CHECKS_OPENED: AtomicUsize = AtomicUsize::new(0);

/// What a session holds while it runs.
enum Access<'processes> {
    /// A landing, which moves `dev`, holds the lock until it is dropped.
    Landing { _lock: Box<LandLock<'processes>> },
    /// A check needs no lock: its worktree is its own.
    Check,
}

pub struct Session<'processes> {
    pub main: PathBuf,
    pub worktree: Worktree,
    // Dropped after `Drop::drop` removes the worktree, so a landing's lock
    // is released last.
    _access: Access<'processes>,
}

/// How to open a session: from where, for what, and how to wait.
pub struct Opening<'a, 'processes> {
    /// Any folder inside the repository.
    pub start: &'a Path,
    pub branch: &'a str,
    pub mode: Mode,
    pub wait: Wait,
    pub interrupted: &'a AtomicBool,
    pub processes: &'processes dyn Processes,
}

impl<'processes> Session<'processes> {
    /// Find the main checkout, then wait for the lock (landings) or claim a
    /// worktree of its own (checks).
    pub fn open(opening: &Opening<'_, 'processes>) -> Result<Self, Failure> {
        let main = main_checkout(opening.start)?;
        let common = PathBuf::from(git_output(
            &main,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?);
        let name = main
            .file_name()
            .ok_or_else(|| format!("The main checkout {} has no folder name", main.display()))?
            .to_string_lossy()
            .into_owned();
        let parent = main
            .parent()
            .ok_or_else(|| format!("The main checkout {} has no parent folder", main.display()))?
            .to_path_buf();
        if opening.mode == Mode::Check {
            let checks = parent.join(format!("{name}-checks"));
            let cache = parent.join(format!("{name}-checks-cache"));
            remove_abandoned_checks(&main, &checks, &cache, opening.processes)?;
            let folder = format!(
                "{}-{}-{}",
                folder_name(opening.branch),
                std::process::id(),
                CHECKS_OPENED.fetch_add(1, Ordering::Relaxed)
            );
            return Ok(Self {
                worktree: Worktree {
                    main: main.clone(),
                    path: checks.join(folder),
                    cache,
                },
                main,
                _access: Access::Check,
            });
        }
        let mut lock = LandLock::join(
            common.join(LOCK_FILE),
            Queue::new(common.join(QUEUE_FOLDER)),
            Claim::own(opening.branch)?,
            opening.processes,
        )?;
        lock.acquire(opening.wait, opening.interrupted, lock::POLL)?;
        Ok(Self {
            worktree: Worktree {
                main: main.clone(),
                path: parent.join(format!("{name}-land")),
                cache: parent.join(format!("{name}-land-cache")),
            },
            main,
            _access: Access::Landing {
                _lock: Box::new(lock),
            },
        })
    }

    /// Create the worktree at `commit`; see [`Worktree::add`].
    pub fn add_worktree(&self, commit: &str) -> Result<(), Failure> {
        self.worktree.add(commit)
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.worktree.remove() {
            steelgum_platform::log::error(format!(
                "Could not remove the worktree {}: {}",
                self.worktree.path.display(),
                ErrorChain(&*error)
            ));
        }
    }
}

/// A branch name as one folder name.
pub fn folder_name(branch: &str) -> String {
    branch
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || character == '-' {
                character
            } else {
                '_'
            }
        })
        .collect()
}

/// Remove check worktrees whose process has ended without removing its own,
/// for example after it was killed. A check folder ends in `-PID-N`.
fn remove_abandoned_checks(
    main: &Path,
    checks: &Path,
    cache: &Path,
    processes: &dyn Processes,
) -> Result<(), Failure> {
    if !checks.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(checks)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let Some(pid) = name
            .as_deref()
            .and_then(|name| name.rsplit('-').nth(1))
            .and_then(|pid| pid.parse::<u32>().ok())
        else {
            continue;
        };
        let owner = Claim {
            pid,
            process_start: None,
            branch: String::new(),
            started: String::new(),
        };
        if processes.running(&owner)? {
            continue;
        }
        steelgum_platform::log::warn(format!(
            "Removing {}, a check worktree whose process {pid} has ended.",
            path.display()
        ));
        Worktree {
            main: main.to_path_buf(),
            path,
            cache: cache.to_path_buf(),
        }
        .remove()?;
    }
    Ok(())
}

/// The first worktree Git lists is the main checkout, wherever land runs from.
fn main_checkout(start: &Path) -> Result<PathBuf, Failure> {
    let list = git_output(start, &["worktree", "list", "--porcelain"])?;
    list.lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .ok_or_else(|| "git worktree list named no main checkout".into())
}

/// Run Git in `directory` and return its trimmed standard output, or an error
/// with the command and Git's message.
pub fn git_output(directory: &Path, arguments: &[&str]) -> Result<String, Failure> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(directory)
        .output()?;
    if !output.status.success() {
        return Err(format!(
            "git {} failed in {}: {}",
            arguments.join(" "),
            directory.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;

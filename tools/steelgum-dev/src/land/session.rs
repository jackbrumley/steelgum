//! The places one landing or check uses: the main checkout, its own
//! workspace (the candidate worktree with the paired games beside it, see
//! `workspace`) and build caches, and for a landing the lock that keeps
//! landings apart.
//!
//! A landing waits its turn for the lock ([`LandLock`]), then uses the
//! fixed workspace `../steelgum-landing`, so Cargo's fingerprints stay valid
//! from one landing to the next. A check never moves `dev`, so it takes no
//! lock: it gets its own workspace, `../steelgum-checks/BRANCH-PID-N`, and
//! any number run at once beside landings. Each verification still holds
//! one of the machine-wide verify slots that `scripts/verify.py` takes.
//! Fetches from `origin` take turns through a short fetch lock, so many
//! checks never collide on Git's ref locks.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use steelgum_platform::error_chain::ErrorChain;

use super::claim::Claim;
use super::flow::{Failure, Mode};
use super::games::{self, GameBranch, GameCheckout, PairedGame};
use super::lock::{self, LandLock, LockFiles, Wait};
use super::process::Processes;
use super::queue::Queue;
use super::workspace::{Caches, Workspace, remove_if_empty};

const LOCK_FILE: &str = "steelgum-land.lock";
const QUEUE_FOLDER: &str = "steelgum-land-queue";
const FETCH_LOCK_FILE: &str = "steelgum-fetch.lock";
const FETCH_QUEUE_FOLDER: &str = "steelgum-fetch-queue";
/// A fetch takes seconds, so its waiters look often.
const FETCH_POLL: Duration = Duration::from_millis(200);

/// Numbers the checks one process opens, so even they never share a folder.
static CHECKS_OPENED: AtomicUsize = AtomicUsize::new(0);

/// What a session holds while it runs.
enum Access<'run> {
    /// A landing, which moves `dev`, holds the lock until it is dropped.
    Landing { _lock: Box<LandLock<'run>> },
    /// A check needs no lock: its workspace is its own.
    Check {
        /// The folder of every check's workspace, removed with the last one.
        checks: PathBuf,
    },
}

pub struct Session<'run> {
    pub main: PathBuf,
    pub workspace: Workspace,
    common: PathBuf,
    branch: String,
    interrupted: &'run AtomicBool,
    processes: &'run dyn Processes,
    // Dropped after `Drop::drop` removes the workspace, so a landing's lock
    // is released last.
    access: Access<'run>,
}

/// How to open a session: from where, for what, and how to wait.
pub struct Opening<'a, 'run> {
    /// Any folder inside the repository.
    pub start: &'a Path,
    pub branch: &'a str,
    pub mode: Mode,
    pub wait: Wait,
    /// The games to verify beside the candidate: `games::PAIRED_GAMES`.
    pub games: &'a [PairedGame],
    /// `--with-game` branches in place of the games' own.
    pub game_branches: &'a [GameBranch],
    pub interrupted: &'run AtomicBool,
    pub processes: &'run dyn Processes,
}

/// The main checkout and the folders land names after it. `cargo dev
/// clean` finds leftovers through the same names.
pub(crate) struct Places {
    pub main: PathBuf,
    common: PathBuf,
    name: String,
    parent: PathBuf,
}

impl Places {
    pub fn find(start: &Path) -> Result<Self, Failure> {
        let main = main_checkout(start)?;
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
        Ok(Self {
            main,
            common,
            name,
            parent,
        })
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        self.parent.join(format!("{}-{suffix}", self.name))
    }

    /// `../steelgum-landing`, the landing workspace.
    pub fn landing_root(&self) -> PathBuf {
        self.sibling("landing")
    }

    /// `../steelgum-land`, the single worktree landings used before they
    /// verified paired games. Only leftovers remain.
    pub fn single_landing_root(&self) -> PathBuf {
        self.sibling("land")
    }

    /// `../steelgum-checks`, which holds one workspace per running check.
    pub fn checks_root(&self) -> PathBuf {
        self.sibling("checks")
    }

    pub fn land_caches(&self) -> Caches {
        self.caches("land")
    }

    pub fn check_caches(&self) -> Caches {
        self.caches("checks")
    }

    fn caches(&self, mode: &str) -> Caches {
        Caches {
            steelgum: self.sibling(&format!("{mode}-cache")),
            games: self.sibling(&format!("{mode}-cache-games")),
        }
    }

    pub fn landing_lock(&self) -> LockFiles {
        LockFiles {
            name: "landing lock",
            path: self.common.join(LOCK_FILE),
            queue: Queue::new(self.common.join(QUEUE_FOLDER)),
        }
    }

    pub fn workspace(&self, root: PathBuf, caches: &Caches, games: &[GameCheckout]) -> Workspace {
        Workspace::new(root, &self.main, &self.name, caches, games)
    }
}

impl<'run> Session<'run> {
    /// Find the main checkout and the paired games, then wait for the lock
    /// (landings) or claim a workspace of its own (checks).
    pub fn open(opening: &Opening<'_, 'run>) -> Result<Self, Failure> {
        let places = Places::find(opening.start)?;
        let games = games::find(&places.main, opening.games, opening.game_branches)?;
        let (workspace, access) = if opening.mode == Mode::Check {
            let checks = places.checks_root();
            let caches = places.check_caches();
            remove_abandoned_checks(&places, &checks, &caches, &games, opening.processes)?;
            let folder = format!(
                "{}-{}-{}",
                folder_name(opening.branch),
                std::process::id(),
                CHECKS_OPENED.fetch_add(1, Ordering::Relaxed)
            );
            let workspace = places.workspace(checks.join(folder), &caches, &games);
            (workspace, Access::Check { checks })
        } else {
            let mut lock = LandLock::join(
                places.landing_lock(),
                Claim::own(opening.branch)?,
                opening.processes,
            )?;
            lock.acquire(opening.wait, opening.interrupted, lock::POLL)?;
            let workspace = places.workspace(places.landing_root(), &places.land_caches(), &games);
            let access = Access::Landing {
                _lock: Box::new(lock),
            };
            (workspace, access)
        };
        Ok(Self {
            main: places.main,
            workspace,
            common: places.common,
            branch: opening.branch.to_owned(),
            interrupted: opening.interrupted,
            processes: opening.processes,
            access,
        })
    }

    /// Check out the candidate at `commit` and the paired games beside it.
    pub fn add_worktree(&self, commit: &str) -> Result<(), Failure> {
        self.workspace.add(commit)
    }

    /// Wait for and hold the fetch lock while the result lives.
    pub fn fetch_lock(&self) -> Result<LandLock<'run>, Failure> {
        let files = LockFiles {
            name: "fetch lock",
            path: self.common.join(FETCH_LOCK_FILE),
            queue: Queue::new(self.common.join(FETCH_QUEUE_FOLDER)),
        };
        let mut lock = LandLock::join(files, Claim::own(&self.branch)?, self.processes)?;
        lock.acquire(Wait::Queue, self.interrupted, FETCH_POLL)?;
        Ok(lock)
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        let removed = self.workspace.remove().and_then(|()| match &self.access {
            Access::Check { checks } => remove_if_empty(checks),
            Access::Landing { .. } => Ok(()),
        });
        if let Err(error) = removed {
            steelgum_platform::log::error(format!(
                "Could not remove the workspace {}: {}",
                self.workspace.root.display(),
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

/// Remove check workspaces whose process has ended without removing its
/// own, for example after it was killed. A check folder ends in `-PID-N`.
fn remove_abandoned_checks(
    places: &Places,
    checks: &Path,
    caches: &Caches,
    games: &[GameCheckout],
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
        let Some(pid) = name.as_deref().and_then(check_pid) else {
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
            "Removing {}, a check workspace whose process {pid} has ended.",
            path.display()
        ));
        places.workspace(path, caches, games).remove()?;
    }
    Ok(())
}

/// The process that runs the check in a check workspace folder named
/// `BRANCH-PID-N`.
pub(crate) fn check_pid(folder: &str) -> Option<u32> {
    folder.rsplit('-').nth(1)?.parse().ok()
}

/// The first worktree Git lists is the main checkout, wherever land runs from.
fn main_checkout(start: &Path) -> Result<PathBuf, Failure> {
    let list = git_output(start, &["worktree", "list", "--porcelain"])?;
    list.lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .ok_or_else(|| "git worktree list named no main checkout".into())
}

/// Whether `ancestor` is an ancestor of `descendant` in the repository at
/// `directory`. Git answers 0 for yes and 1 for no; anything else is an error.
pub fn is_ancestor(directory: &Path, ancestor: &str, descendant: &str) -> Result<bool, Failure> {
    let output = Command::new("git")
        .args(["merge-base", "--is-ancestor", ancestor, descendant])
        .current_dir(directory)
        .output()?;
    match output.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!(
            "git merge-base --is-ancestor {ancestor} {descendant} failed in {}: {}",
            directory.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
        .into()),
    }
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

//! Leftover land and check workspaces, and the build caches beside them.
//!
//! - A check workspace (`../steelgum-checks/BRANCH-PID-N`) is removed once
//!   its process has ended; a running check keeps it.
//! - The landing workspace (`../steelgum-landing`) and the single worktree
//!   older landings used (`../steelgum-land`) are removed only while `clean`
//!   itself holds the landing lock, taken without waiting: a running or
//!   queued landing keeps them.
//! - Build caches (`../steelgum-land-cache` and the others) stay; only their
//!   target folders over the budget are wiped.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::land::claim::{self, Claim, Found};
use crate::land::flow::Failure;
use crate::land::games::{GameCheckout, PAIRED_GAMES};
use crate::land::lock::{self, LandLock, Wait};
use crate::land::process::Processes;
use crate::land::session::{Places, check_pid};
use crate::land::workspace::remove_if_empty;
use crate::land::worktree::Worktree;

use super::in_use::{self, Verdict};
use super::plan::{Action, Line, Options, measure_all};
use super::targets::{target_folders, wipe};

/// The kind of a build cache line.
pub const CACHE: &str = "cache";

static NEVER_INTERRUPTED: AtomicBool = AtomicBool::new(false);

/// Whether `path` lies in a folder land manages, so it is not listed as an
/// ordinary worktree.
pub fn owns(places: &Places, path: &Path) -> bool {
    [
        places.landing_root(),
        places.single_landing_root(),
        places.checks_root(),
    ]
    .iter()
    .any(|root| path.starts_with(root))
}

pub fn clean(
    places: &Places,
    options: Options,
    processes: &dyn Processes,
) -> Result<Vec<Line>, Failure> {
    let mut lines = checks(places, options, processes)?;
    lines.extend(landings(places, options, processes)?);
    let land = places.land_caches();
    let check = places.check_caches();
    for cache in [land.steelgum, land.games, check.steelgum, check.games] {
        if cache.is_dir() {
            let bytes = measure(&cache)?;
            let keep = "a build cache: only target folders over the budget are wiped";
            lines.push(line(CACHE, cache, bytes, Action::Keep(keep.into())));
        }
    }
    Ok(lines)
}

/// The paired games cloned on this machine, for removing their worktrees.
fn games(places: &Places) -> Vec<GameCheckout> {
    let Some(parent) = places.main.parent() else {
        return Vec::new();
    };
    PAIRED_GAMES
        .iter()
        .filter(|game| parent.join(game.folder).join(".git").exists())
        .map(|game| GameCheckout {
            game: *game,
            main: parent.join(game.folder),
            branch: game.branch.to_owned(),
            commit: String::new(),
        })
        .collect()
}

fn checks(
    places: &Places,
    options: Options,
    processes: &dyn Processes,
) -> Result<Vec<Line>, Failure> {
    let root = places.checks_root();
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut lines = Vec::new();
    for entry in fs::read_dir(&root)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let Some(pid) = name.as_deref().and_then(check_pid) else {
            let bytes = measure(&path)?;
            lines.push(line(
                "check",
                path,
                bytes,
                Action::Keep("not a check workspace".into()),
            ));
            continue;
        };
        let owner = Claim {
            pid,
            process_start: None,
            branch: String::new(),
            started: String::new(),
        };
        let bytes = measure(&path)?;
        let action = if processes.running(&owner)? {
            Action::Keep(format!("its check is running as pid {pid}"))
        } else {
            let reason = format!("its check, pid {pid}, has ended");
            let workspace = places.workspace(path.clone(), &places.check_caches(), &games(places));
            remove(options, &path, reason, || workspace.remove())
        };
        lines.push(line("check", path, bytes, action));
    }
    if options.apply {
        remove_if_empty(&root)?;
    }
    Ok(lines)
}

fn landings(
    places: &Places,
    options: Options,
    processes: &dyn Processes,
) -> Result<Vec<Line>, Failure> {
    let roots: Vec<PathBuf> = [places.landing_root(), places.single_landing_root()]
        .into_iter()
        .filter(|root| root.exists())
        .collect();
    if roots.is_empty() {
        return Ok(Vec::new());
    }
    let files = places.landing_lock();
    if !options.apply {
        let blocker = match claim::read(&files.path)? {
            Found::Missing => match files.queue.waiting()? {
                0 => None,
                count => Some(format!("{count} landing(s) queued")),
            },
            Found::Claim(holder) => {
                Some(format!("a landing holds the lock: {}", holder.describe()))
            }
            Found::Unreadable { text, .. } => {
                Some(format!("a landing holds the lock: {:?}", text.trim()))
            }
        };
        let action = match blocker {
            Some(reason) => Action::Keep(reason),
            None => Action::Remove("no landing is running".into()),
        };
        return roots
            .into_iter()
            .map(|root| {
                Ok(line(
                    "landing",
                    root.clone(),
                    measure(&root)?,
                    action.clone(),
                ))
            })
            .collect();
    }
    let mut held = LandLock::join(files, Claim::own("cargo dev clean")?, processes)?;
    if let Err(error) = held.acquire(Wait::FailFast, &NEVER_INTERRUPTED, lock::POLL) {
        let reason = steelgum_platform::error_chain::ErrorChain(&*error).to_string();
        return roots
            .into_iter()
            .map(|root| {
                let bytes = measure(&root)?;
                Ok(line("landing", root, bytes, Action::Keep(reason.clone())))
            })
            .collect();
    }
    let mut lines = Vec::new();
    for root in roots {
        let reason = "no landing is running".to_owned();
        let bytes = measure(&root)?;
        let action = if root == places.landing_root() {
            let workspace = places.workspace(root.clone(), &places.land_caches(), &games(places));
            remove(options, &root, reason, || workspace.remove())
        } else {
            let worktree = Worktree {
                main: places.main.clone(),
                path: root.clone(),
                cache: places.land_caches().steelgum,
            };
            remove(options, &root, reason, || worktree.remove())
        };
        lines.push(line("landing", root, bytes, action));
    }
    held.release()?;
    Ok(lines)
}

/// Keep `root` while a running process uses it; else, with `apply`, wipe
/// the target folders below it and then run `remove`.
fn remove(
    options: Options,
    root: &Path,
    reason: String,
    remove: impl FnOnce() -> Result<(), Failure>,
) -> Action {
    let reason = match in_use::check(root) {
        Verdict::Keep(why) => return Action::Keep(why),
        Verdict::Free(note) => in_use::with_note(&reason, note),
    };
    if !options.apply {
        return Action::Remove(reason);
    }
    let targets = match target_folders(root) {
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
    match remove() {
        Ok(()) => Action::Removed(reason),
        Err(error) => {
            Action::Failed(steelgum_platform::error_chain::ErrorChain(&*error).to_string())
        }
    }
}

/// The bytes of the target folders below `path`.
fn measure(path: &Path) -> Result<u64, Failure> {
    if !path.is_dir() {
        return Ok(0);
    }
    Ok(measure_all(&target_folders(path)?)?.iter().sum())
}

fn line(kind: &str, path: PathBuf, bytes: u64, action: Action) -> Line {
    Line {
        kind: kind.into(),
        path,
        branch: None,
        bytes,
        action,
    }
}

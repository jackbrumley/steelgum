//! Cargo target folders: finding them, measuring them, telling whether a
//! build is using one, and wiping one whole.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use steelgum_platform::error_chain::ErrorChain;

use super::in_use::{self, Verdict};

/// Cargo writes this file into every target folder it creates.
pub const CARGO_CACHE_TAG: &str = "CACHEDIR.TAG";
/// Cargo holds this file locked in a profile folder while it builds there.
const CARGO_BUILD_LOCK: &str = ".cargo-lock";
/// How deep below a target folder Cargo's build locks sit:
/// `debug/.cargo-lock` or `x86_64-pc-windows-gnu/debug/.cargo-lock`.
const BUILD_LOCK_DEPTH: usize = 3;

/// Cargo target folders below `root`, without descending into them or into
/// nested Git checkouts, such as worktrees under `.claude/worktrees`, which
/// are measured on their own.
pub fn target_folders(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    if !root.is_dir() {
        return Ok(found);
    }
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() || entry.file_name() == ".git" {
                continue;
            }
            let path = entry.path();
            if path.join(CARGO_CACHE_TAG).is_file() {
                found.push(path);
            } else if !path.join(".git").exists() {
                pending.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Bytes `path` takes on disk. A file reached through several hard links,
/// as Cargo makes for its outputs, counts once.
pub fn disk_usage(path: &Path) -> io::Result<u64> {
    let mut seen = HashSet::new();
    let mut total = 0;
    let mut pending = vec![path.to_path_buf()];
    while let Some(next) = pending.pop() {
        let metadata = match fs::symlink_metadata(&next) {
            Ok(metadata) => metadata,
            // A build may remove files while they are counted.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        if metadata.is_dir() {
            for entry in fs::read_dir(&next)? {
                pending.push(entry?.path());
            }
        }
        total += stored_bytes(&metadata, &mut seen);
    }
    Ok(total)
}

#[cfg(unix)]
fn stored_bytes(metadata: &fs::Metadata, seen: &mut HashSet<(u64, u64)>) -> u64 {
    use std::os::unix::fs::MetadataExt;
    if metadata.nlink() > 1 && !seen.insert((metadata.dev(), metadata.ino())) {
        return 0;
    }
    metadata.blocks() * 512
}

#[cfg(not(unix))]
fn stored_bytes(metadata: &fs::Metadata, _seen: &mut HashSet<(u64, u64)>) -> u64 {
    metadata.len()
}

/// Whether a Cargo build is running in `target` now: it holds one of the
/// profile folders' build locks.
pub fn building(target: &Path) -> io::Result<bool> {
    let mut pending = vec![(target.to_path_buf(), 0)];
    while let Some((folder, depth)) = pending.pop() {
        let lock = folder.join(CARGO_BUILD_LOCK);
        if lock.is_file() && locked(&lock)? {
            return Ok(true);
        }
        if depth == BUILD_LOCK_DEPTH {
            continue;
        }
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                pending.push((entry.path(), depth + 1));
            }
        }
    }
    Ok(false)
}

fn locked(lock: &Path) -> io::Result<bool> {
    let file = fs::OpenOptions::new().read(true).write(true).open(lock)?;
    match file.try_lock() {
        Ok(()) => {
            file.unlock()?;
            Ok(false)
        }
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(error),
    }
}

/// Wipe a target folder whole, unless a build or another running process is
/// using it.
pub fn wipe(target: &Path) -> Result<(), String> {
    match building(target) {
        Ok(false) => {}
        Ok(true) => return Err("a Cargo build is running in it".into()),
        Err(error) => {
            return Err(format!(
                "could not check its build locks: {}",
                ErrorChain(&error)
            ));
        }
    }
    if let Verdict::Keep(reason) = in_use::check(target) {
        return Err(reason);
    }
    fs::remove_dir_all(target)
        .map_err(|error| format!("could not remove it: {}", ErrorChain(&error)))
}

/// Bytes as a short decimal figure: `12.3 GB`.
pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "kB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("steelgum-targets-{name}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn finds_cargo_target_folders_without_entering_them_or_nested_checkouts() {
        let root = folder("find");
        for path in [
            "target",
            "apps/app/target",
            "apps/app/src",
            "target/debug/nested",
            ".claude/worktrees/agent/target",
        ] {
            fs::create_dir_all(root.join(path)).unwrap();
        }
        for target in [
            "target",
            "apps/app/target",
            "target/debug/nested",
            ".claude/worktrees/agent/target",
        ] {
            fs::write(root.join(target).join(CARGO_CACHE_TAG), "").unwrap();
        }
        fs::write(root.join(".claude/worktrees/agent/.git"), "gitdir: x").unwrap();
        let found = target_folders(&root).unwrap();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [root.join("apps/app/target"), root.join("target")]);
    }

    #[test]
    fn measures_hard_links_once_and_sees_a_running_build() {
        let root = folder("measure");
        let debug = root.join("target/debug");
        fs::create_dir_all(&debug).unwrap();
        fs::write(debug.join("big"), vec![1_u8; 64 * 1024]).unwrap();
        let alone = disk_usage(&root).unwrap();
        fs::hard_link(debug.join("big"), debug.join("linked")).unwrap();
        assert_eq!(disk_usage(&root).unwrap(), alone);
        assert!(alone >= 64 * 1024, "{alone}");

        let lock = debug.join(CARGO_BUILD_LOCK);
        fs::write(&lock, "").unwrap();
        assert!(!building(&root.join("target")).unwrap());
        let holder = fs::OpenOptions::new().write(true).open(&lock).unwrap();
        holder.lock().unwrap();
        assert!(building(&root.join("target")).unwrap());
        assert!(wipe(&root.join("target")).unwrap_err().contains("running"));
        // Unlock explicitly rather than by closing: a flock belongs to the open
        // file description, and a child that another test forks at this moment
        // shares it until its exec closes it, so closing ours alone may leave
        // the lock held.
        holder.unlock().unwrap();
        drop(holder);
        wipe(&root.join("target")).unwrap();
        assert!(!root.join("target").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn prints_sizes_in_decimal_units() {
        assert_eq!(human(999), "999 B");
        assert_eq!(human(25_000_000_000), "25.0 GB");
        assert_eq!(human(1_300_000_000_000), "1.3 TB");
    }
}

//! The places one landing uses: the main checkout, the temporary worktree
//! beside it, the build cache that outlives the worktree, and the lock that
//! keeps two landings apart.
//!
//! The worktree sits next to the main checkout, never inside it: Cargo reads
//! every `.cargo/config.toml` above the working directory, so a worktree
//! nested in the checkout would also pick up the checkout's configuration.
//! Its path is the same on every run so Cargo's fingerprints for Steelgum's
//! own crates stay valid, and its `target` folders move to the cache beside it
//! when it is removed, so the next landing builds incrementally.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use steelgum_platform::error_chain::ErrorChain;

use super::flow::Failure;

/// Cargo writes this file into every target folder it creates.
const CARGO_CACHE_TAG: &str = "CACHEDIR.TAG";
const LOCK_FILE: &str = "steelgum-land.lock";

pub struct Session {
    pub main: PathBuf,
    pub worktree: PathBuf,
    cache: PathBuf,
    lock: PathBuf,
}

impl Session {
    /// Find the main checkout from the current directory and take the lock.
    pub fn open() -> Result<Self, Failure> {
        let main = main_checkout()?;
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
            .ok_or_else(|| format!("The main checkout {} has no parent folder", main.display()))?;
        let lock = common.join(LOCK_FILE);
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .map_err(|error| match error.kind() {
                io::ErrorKind::AlreadyExists => format!(
                    "Another landing holds {}. If none is running, delete that file and run land again.",
                    lock.display()
                ),
                _ => format!("Could not create {}: {}", lock.display(), ErrorChain(&error)),
            })?;
        io::Write::write_all(&mut file, format!("{}\n", std::process::id()).as_bytes())?;
        Ok(Self {
            worktree: parent.join(format!("{name}-land")),
            cache: parent.join(format!("{name}-land-cache")),
            main,
            lock,
        })
    }

    /// Create the temporary worktree at `commit`, detached, with the cached
    /// target folders moved back in. A worktree a crashed run left behind is
    /// removed first: holding the lock means no other landing uses it.
    pub fn add_worktree(&self, commit: &str) -> Result<(), Failure> {
        if self.worktree.exists() {
            self.remove_worktree()?;
        }
        git_output(&self.main, &["worktree", "prune"])?;
        let path = self.worktree.to_string_lossy();
        git_output(&self.main, &["worktree", "add", "--detach", &path, commit])?;
        for target in target_folders(&self.cache)? {
            let destination = self.worktree.join(target.strip_prefix(&self.cache)?);
            if destination.parent().is_some_and(Path::is_dir) && !destination.exists() {
                fs::rename(&target, &destination)?;
            }
        }
        Ok(())
    }

    /// Keep the build cache, then remove the temporary worktree.
    pub fn remove_worktree(&self) -> Result<(), Failure> {
        if !self.worktree.exists() {
            return Ok(());
        }
        for target in target_folders(&self.worktree)? {
            let destination = self.cache.join(target.strip_prefix(&self.worktree)?);
            if destination.exists() {
                fs::remove_dir_all(&destination)?;
            }
            fs::create_dir_all(
                destination
                    .parent()
                    .ok_or("A target folder has no parent")?,
            )?;
            fs::rename(&target, &destination)?;
        }
        let path = self.worktree.to_string_lossy();
        git_output(&self.main, &["worktree", "remove", "--force", &path]).map_err(|error| {
            format!(
                "{}\n{} is not a worktree land can remove. Move it away and run land again.",
                ErrorChain(&*error),
                self.worktree.display()
            )
        })?;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = self.remove_worktree() {
            steelgum_platform::log::error(format!(
                "Could not remove the landing worktree: {}",
                ErrorChain(&*error)
            ));
        }
        if let Err(error) = fs::remove_file(&self.lock) {
            steelgum_platform::log::error(format!(
                "Could not release {}: {}",
                self.lock.display(),
                ErrorChain(&error)
            ));
        }
    }
}

/// The first worktree Git lists is the main checkout, wherever land runs from.
fn main_checkout() -> Result<PathBuf, Failure> {
    let list = git_output(Path::new("."), &["worktree", "list", "--porcelain"])?;
    list.lines()
        .find_map(|line| line.strip_prefix("worktree "))
        .map(PathBuf::from)
        .ok_or_else(|| "git worktree list named no main checkout".into())
}

/// Cargo target folders below `root`, without descending into them.
fn target_folders(root: &Path) -> io::Result<Vec<PathBuf>> {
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
            } else {
                pending.push(path);
            }
        }
    }
    Ok(found)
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
mod tests {
    use super::*;

    #[test]
    fn finds_cargo_target_folders_without_entering_them() {
        let root =
            std::env::temp_dir().join(format!("steelgum-land-targets-{}", std::process::id()));
        for folder in [
            "target",
            "apps/app/target",
            "apps/app/src",
            "target/debug/nested",
        ] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        fs::write(root.join("target").join(CARGO_CACHE_TAG), "").unwrap();
        fs::write(root.join("apps/app/target").join(CARGO_CACHE_TAG), "").unwrap();
        fs::write(root.join("target/debug/nested").join(CARGO_CACHE_TAG), "").unwrap();
        let mut found = target_folders(&root).unwrap();
        found.sort();
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, [root.join("apps/app/target"), root.join("target")]);
    }
}

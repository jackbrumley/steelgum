//! The temporary worktree a landing or check rebases and verifies in, and
//! the build cache that outlives it.
//!
//! A worktree sits beside the main checkout, never inside it: Cargo reads
//! every `.cargo/config.toml` above the working directory, so a worktree
//! nested in the checkout would also pick up the checkout's configuration.
//! When it is removed its Cargo `target` folders move to the cache, and the
//! next worktree takes them back, so it builds incrementally.
//!
//! Several checks share one cache. Each target folder moves with one rename,
//! so a check takes only folders no other check has taken, and a returning
//! check keeps a folder another check already returned and drops its own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use steelgum_platform::error_chain::ErrorChain;

use crate::clean::targets::target_folders;

use super::flow::Failure;
use super::session::git_output;

#[derive(Debug, Clone, PartialEq)]
pub struct Worktree {
    pub main: PathBuf,
    pub path: PathBuf,
    pub cache: PathBuf,
}

impl Worktree {
    /// Create the worktree at `commit`, detached, with the cached target
    /// folders moved in. A worktree left at this path by a crashed run is
    /// removed first: only this process uses this path.
    pub fn add(&self, commit: &str) -> Result<(), Failure> {
        if self.path.exists() {
            self.remove()?;
        }
        git_output(&self.main, &["worktree", "prune"])?;
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let path = self.path.to_string_lossy();
        git_output(&self.main, &["worktree", "add", "--detach", &path, commit])?;
        for target in target_folders(&self.cache)? {
            let destination = self.path.join(target.strip_prefix(&self.cache)?);
            if destination.parent().is_some_and(Path::is_dir) && !destination.exists() {
                match fs::rename(&target, &destination) {
                    // Another check took this folder first.
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    moved => moved?,
                }
            }
        }
        Ok(())
    }

    /// Return the target folders to the cache, then remove the worktree.
    pub fn remove(&self) -> Result<(), Failure> {
        if !self.path.exists() {
            return Ok(());
        }
        for target in target_folders(&self.path)? {
            let destination = self.cache.join(target.strip_prefix(&self.path)?);
            fs::create_dir_all(
                destination
                    .parent()
                    .ok_or("A target folder has no parent")?,
            )?;
            // Another check may have returned this folder first: its copy
            // stays and this one goes.
            let kept = if destination.exists() {
                Err("the cache already holds it".to_owned())
            } else {
                fs::rename(&target, &destination).map_err(|error| ErrorChain(&error).to_string())
            };
            if let Err(reason) = kept {
                steelgum_platform::log::info(format!(
                    "Dropped the build folder {} instead of caching it: {reason}",
                    target.display()
                ));
                fs::remove_dir_all(&target)?;
            }
        }
        let path = self.path.to_string_lossy();
        git_output(&self.main, &["worktree", "remove", "--force", &path]).map_err(|error| {
            format!(
                "{}\n{} is not a worktree land can remove. Move it away and run land again.",
                ErrorChain(&*error),
                self.path.display()
            )
        })?;
        Ok(())
    }
}

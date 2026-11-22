//! Where agent captures are kept, and log trimming they share.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use sha2::{Digest as _, Sha256};

/// Agent capture runs, from the game or the isolated renderer, kept per worktree in the state directory.
const KEEP_CAPTURE_RUNS: usize = 10;

pub(crate) fn capture_directory(state: &Path, worktree: &Path) -> Result<PathBuf> {
    let key = format!(
        "{:x}",
        Sha256::digest(worktree.as_os_str().as_encoded_bytes())
    );
    let parent = state.join("agent-captures-v1").join(key);
    std::fs::create_dir_all(&parent)?;
    let mut runs: Vec<_> = std::fs::read_dir(&parent)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    runs.sort();
    for old in runs.iter().rev().skip(KEEP_CAPTURE_RUNS - 1) {
        std::fs::remove_dir_all(old)
            .with_context(|| format!("Could not remove old capture {}", old.display()))?;
    }
    let directory = parent.join(format!("{:019}", chrono::Utc::now().timestamp_millis()));
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

pub(crate) fn tail(text: &str, lines: usize) -> String {
    let all: Vec<_> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

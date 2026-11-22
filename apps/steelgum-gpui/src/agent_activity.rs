//! A short per-worktree log of what agents changed through Steelgum's MCP tools.
//!
//! The Agent Access settings page shows the latest entries so the person can
//! see what agents did. The log is local tool state, kept outside the project.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const DIRECTORY: &str = "agent-activity-v1";
const KEEP: usize = 200;
const MAX_LOG_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Activity {
    pub(crate) at: String,
    pub(crate) tool: String,
    pub(crate) summary: String,
}

pub(crate) fn record(state: &Path, worktree: &Path, tool: &str, summary: String) -> Result<()> {
    let path = log_path(state, worktree)?;
    let directory = path.parent().context("Agent activity log has no folder")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("Could not create {}", directory.display()))?;
    // The MCP servers of several agents can append at the same time.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .context("Could not open the agent activity lock")?;
    lock.lock()
        .context("Could not lock the agent activity log")?;
    let mut entries = read(&path)?;
    entries.push(Activity {
        at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        tool: tool.to_owned(),
        summary,
    });
    let start = entries.len().saturating_sub(KEEP);
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    for entry in &entries[start..] {
        serde_json::to_writer(file.as_file_mut(), entry)?;
        file.write_all(b"\n")?;
    }
    file.persist(&path)
        .map_err(|error| error.error)
        .with_context(|| format!("Could not save {}", path.display()))?;
    Ok(())
}

/// The newest entries first.
pub(crate) fn recent(state: &Path, worktree: &Path, limit: usize) -> Result<Vec<Activity>> {
    let mut entries = read(&log_path(state, worktree)?)?;
    entries.reverse();
    entries.truncate(limit);
    Ok(entries)
}

fn read(path: &Path) -> Result<Vec<Activity>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(error).with_context(|| format!("Could not read {}", path.display()));
        }
    };
    ensure!(
        text.len() as u64 <= MAX_LOG_BYTES,
        "{} exceeds the agent activity size limit",
        path.display()
    );
    text.lines()
        .map(|line| {
            serde_json::from_str(line)
                .with_context(|| format!("Could not decode an entry in {}", path.display()))
        })
        .collect()
}

fn log_path(state: &Path, worktree: &Path) -> Result<PathBuf> {
    ensure!(
        worktree.is_absolute(),
        "Agent activity needs an absolute worktree path"
    );
    let key = format!(
        "{:x}",
        Sha256::digest(worktree.as_os_str().as_encoded_bytes())
    );
    Ok(state.join(DIRECTORY).join(format!("{key}.jsonl")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_newest_entries_per_worktree() -> Result<()> {
        let state = tempfile::tempdir()?;
        let game = state.path().join("game");
        let other = state.path().join("other");
        for index in 0..KEEP + 5 {
            record(
                state.path(),
                &game,
                "steelgum_edit_object",
                format!("edit {index}"),
            )?;
        }
        record(
            state.path(),
            &other,
            "steelgum_resolve_flag",
            "flag-1".to_owned(),
        )?;

        let latest = recent(state.path(), &game, 3)?;
        assert_eq!(latest.len(), 3);
        assert_eq!(latest[0].summary, format!("edit {}", KEEP + 4));
        assert_eq!(recent(state.path(), &game, usize::MAX)?.len(), KEEP);
        assert_eq!(
            recent(state.path(), &other, 10)?[0].tool,
            "steelgum_resolve_flag"
        );
        assert!(recent(state.path(), &state.path().join("none"), 10)?.is_empty());
        Ok(())
    }
}

//! The Agents panel's state: the open project's agent activity log, kept
//! current by watching the log file, and which rows and entry are open.
//!
//! Agents write the log through Steelgum's MCP tools; see
//! `crate::agent_activity`. The panel only reads it.

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::Context as _;
use gpui::{Context, Task};

use super::ReviewWindow;
use crate::agent_activity::{self, Log};
use steelgum_platform::error_chain::ErrorChain;

#[cfg(all(test, target_os = "linux"))]
mod tests;
mod view;

const POLL_INTERVAL: Duration = Duration::from_millis(750);

type FileStamp = Result<(SystemTime, u64), io::ErrorKind>;

#[derive(Default)]
pub(super) struct AgentPanel {
    /// The latest read of the log, or why it could not be read.
    log: Option<Result<Arc<Log>, String>>,
    watch: Option<Task<()>>,
    /// Session and agent row keys whose recent calls are shown.
    expanded: HashSet<String>,
    /// The entry and image shown in the Agent Activity pane.
    opened: Option<(u64, usize)>,
}

impl ReviewWindow {
    /// Follow the open project's agent activity log until another project opens.
    pub(super) fn watch_agent_activity(&mut self, cx: &mut Context<Self>) {
        self.agents.watch = None;
        self.agents.log = None;
        self.agents.opened = None;
        let Some((repo, _)) = &self.project.source else {
            return;
        };
        let paths = crate::user_dirs::state()
            .context("No Steelgum state directory is available")
            .and_then(|state| {
                let worktree = repo
                    .canonicalize()
                    .with_context(|| format!("Could not open {}", repo.display()))?;
                let log = agent_activity::log_path(&state, &worktree)?;
                Ok((state, worktree, log))
            });
        let (state, worktree, log) = match paths {
            Ok(paths) => paths,
            Err(error) => {
                self.agents.log = Some(Err(ErrorChain(error.as_ref()).to_string()));
                return;
            }
        };
        self.agents.watch = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let mut seen: Option<FileStamp> = None;
            loop {
                let (state, worktree, log, previous) =
                    (state.clone(), worktree.clone(), log.clone(), seen);
                let (stamp, update) = executor
                    .spawn(async move { poll(&state, &worktree, &log, previous) })
                    .await;
                seen = Some(stamp);
                if let Some(update) = update {
                    let applied = this.update(cx, |window, cx| {
                        window.agents.log = Some(update.map(Arc::new));
                        cx.notify();
                    });
                    if applied.is_err() {
                        break;
                    }
                }
                executor.timer(POLL_INTERVAL).await;
            }
        }));
    }

    fn toggle_agent_row(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.agents.expanded.remove(key) {
            self.agents.expanded.insert(key.to_owned());
        }
        cx.notify();
    }

    fn open_agent_entry(&mut self, seq: u64, image: usize, cx: &mut Context<Self>) {
        self.agents.opened = Some((seq, image));
        self.show_tool(super::Tool::AgentEntry);
        cx.notify();
    }

    /// One logged call, when the log has been read and still keeps it.
    pub(super) fn agent_log_entry(&self, seq: u64) -> Option<agent_activity::Entry> {
        match &self.agents.log {
            Some(Ok(log)) => log.entries.iter().find(|entry| entry.seq == seq).cloned(),
            _ => None,
        }
    }

    /// Select an object an agent touched, when the open scene has it.
    fn select_agent_object(&mut self, id: String, cx: &mut Context<Self>) {
        self.show_tool(super::Tool::Objects);
        self.select_object(id, cx);
    }

    /// Whether an object an agent named is in the scene the window shows.
    fn agent_object_shown(&self, scene: Option<&Path>, id: &str) -> bool {
        let same_scene = match (scene, &self.project.source) {
            (Some(scene), Some((_, open))) => scene == open,
            (None, _) => true,
            (Some(_), None) => false,
        };
        same_scene && self.scene_revision().object(id).is_some()
    }
}

/// Read the log when its file changed since `previous`.
fn poll(
    state: &Path,
    worktree: &Path,
    log: &Path,
    previous: Option<FileStamp>,
) -> (FileStamp, Option<Result<Log, String>>) {
    let stamp = std::fs::metadata(log)
        .and_then(|metadata| Ok((metadata.modified()?, metadata.len())))
        .map_err(|error| error.kind());
    if previous.as_ref() == Some(&stamp) {
        return (stamp, None);
    }
    let read = agent_activity::read_log(state, worktree)
        .map_err(|error| ErrorChain(error.as_ref()).to_string());
    (stamp, Some(read))
}

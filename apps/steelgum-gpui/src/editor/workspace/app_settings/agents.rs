//! The Agent Access settings page, which turns Steelgum's MCP tools on or off.

use anyhow::{Context as _, Result};
use gpui::{ClipboardItem, Context, Div, div, prelude::*};
use serde_json::json;

use super::ReviewWindow;
use crate::settings::{AgentSettings, Settings};
use crate::ui::tokens::{SPACE_1, SPACE_2};
use crate::ui::{action, note};

const RECENT_ACTIVITY: usize = 10;

impl ReviewWindow {
    pub(super) fn agent_settings(&self, cx: &mut Context<Self>) -> Div {
        let enabled = self.settings.agents.mcp_enabled;
        let toggle = |id: &'static str, title: &'static str, value: bool| {
            action(id, title, value == enabled)
                .aria_label(format!("MCP tools: {title}"))
                .aria_toggled(if value == enabled {
                    gpui::accesskit::Toggled::True
                } else {
                    gpui::accesskit::Toggled::False
                })
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.save_agent_settings(AgentSettings { mcp_enabled: value }, cx);
                }))
        };
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(SPACE_2)
            .child(note(
                "Agent access lets coding agents on this computer, such as Claude Code, use Steelgum's MCP tools.",
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_1)
                    .child(note("MCP tools"))
                    .child(
                        div()
                            .flex()
                            .gap(SPACE_1)
                            .child(toggle("agent-access-off", "Off", false))
                            .child(toggle("agent-access-on", "On", true)),
                    ),
            )
            .child(note(if enabled {
                "Agents can read the project, validate it, edit scene objects, read your review flags, run editor commands and capture the open window."
            } else {
                "Agents that start the Steelgum MCP server receive an error until you turn this on."
            }))
            .child(note(
                "An agent starts the server itself with steelgum --mcp and talks to it through standard input and output. It opens no network port, so only programs running on this computer as your user can reach it.",
            ))
            .child(self.agent_queue())
            .child(
                action("copy-mcp-config", "Copy MCP Configuration", false).on_click(
                    cx.listener(|view, _, _, cx| {
                        match mcp_configuration() {
                            Ok(text) => {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                view.status = Some(
                                    "Copied the MCP configuration for this Steelgum executable."
                                        .to_owned(),
                                );
                            }
                            Err(error) => {
                                view.status = Some(format!(
                                    "Could not build the MCP configuration: {error:#}"
                                ));
                            }
                        }
                        cx.notify();
                    }),
                ),
            )
    }

    /// The open project's unresolved flags and the latest agent changes.
    fn agent_queue(&self) -> Div {
        let Some((root, _)) = &self.project.source else {
            return div().child(note(
                "Open a project to see its review flags and agent activity.",
            ));
        };
        let loaded = crate::editor::state_directory()
            .context("No Steelgum state directory is available")
            .and_then(|state| {
                let worktree = root.canonicalize()?;
                let flags = crate::review_flags::list(&state, &worktree)?
                    .into_iter()
                    .filter(|flag| flag.resolution.is_none())
                    .collect::<Vec<_>>();
                let activity = crate::agent_activity::recent(&state, &worktree, RECENT_ACTIVITY)?;
                Ok((flags, activity))
            });
        let (flags, activity) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => return div().child(note(format!("{error:#}"))),
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(note(format!("Open review flags: {}", flags.len())));
        if flags.is_empty() {
            panel = panel.child(div().child("None. Use Flag for Review on an object to add one."));
        }
        for flag in &flags {
            let note_text = if flag.note.is_empty() {
                "No note".to_owned()
            } else {
                flag.note.clone()
            };
            panel = panel
                .child(div().child(format!("{} · {} · {}", flag.id, flag.object_id, note_text)));
        }
        panel = panel.child(note("Recent agent changes"));
        if activity.is_empty() {
            panel = panel.child(div().child("No agent changes yet."));
        }
        for entry in &activity {
            let time = entry.at.get(11..16).unwrap_or(&entry.at);
            panel = panel.child(div().child(format!("{time} · {}", entry.summary)));
        }
        panel
    }

    fn save_agent_settings(&mut self, agents: AgentSettings, cx: &mut Context<Self>) {
        if self.settings.agents == agents {
            return;
        }
        let next = Settings {
            agents,
            ..self.settings
        };
        match Settings::path().and_then(|path| next.save(&path)) {
            Ok(()) => self.settings = next,
            Err(error) => self.status = Some(format!("{error:#}")),
        }
        cx.notify();
    }
}

/// An `.mcp.json` entry that starts this executable's MCP server.
fn mcp_configuration() -> Result<String> {
    let executable = std::env::current_exe()?;
    Ok(serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "steelgum": {"command": executable, "args": ["--mcp"]}
        }
    }))?)
}

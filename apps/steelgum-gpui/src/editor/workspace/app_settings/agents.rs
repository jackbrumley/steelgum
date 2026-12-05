//! The Agent Access settings page, which turns Steelgum's MCP tools on or
//! off and chooses whether agents may open and switch projects.

use anyhow::{Context as _, Result};
use gpui::{ClipboardItem, Context, Div, div, prelude::*};
use serde_json::json;

use super::{ReviewWindow, Tool};
use crate::settings::{AgentSettings, Settings};
use crate::ui::tokens::{SPACE_1, SPACE_2};
use crate::ui::{action, note};
use steelgum_platform::error_chain::ErrorChain;

impl ReviewWindow {
    pub(super) fn agent_settings(&self, cx: &mut Context<Self>) -> Div {
        let agents = self.settings.agents;
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(SPACE_2)
            .child(note(
                "Agent access lets coding agents on this computer, such as Claude Code, use Steelgum's MCP tools.",
            ))
            .child(on_off(
                "MCP tools",
                ["agent-access-off", "agent-access-on"],
                agents.mcp_enabled,
                |agents, value| agents.mcp_enabled = value,
                cx,
            ))
            .child(note(if agents.mcp_enabled {
                "Agents can read the project, validate it, edit scene objects, read your review flags, run editor commands and capture the open window."
            } else {
                "Agents that start the Steelgum MCP server receive an error until you turn this on."
            }))
            .child(on_off(
                "Agents may open and switch projects",
                ["agent-projects-off", "agent-projects-on"],
                agents.open_projects,
                |agents, value| agents.open_projects = value,
                cx,
            ))
            .child(note(if agents.open_projects {
                "Agents can open a project folder or a recent project in this window with the project.open and project.open_recent commands."
            } else {
                "Agents cannot open or switch this window's project. The project menu and the command palette still work for you."
            }))
            .child(note(
                "An agent starts the server itself with steelgum --mcp and talks to it through standard input and output. It opens no network port, so only programs running on this computer as your user can reach it.",
            ))
            .child(self.agent_queue())
            .when(!self.projects.closed, |page| {
                page.child(
                    action("show-agents-panel", "Show Agent Activity", false).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.open_navigation_tool(Tool::Agents, cx);
                        }),
                    ),
                )
            })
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
                                    "Could not build the MCP configuration: {}",
                                    ErrorChain(error.as_ref())
                                ));
                            }
                        }
                        cx.notify();
                    }),
                ),
            )
    }

    /// The open project's unresolved flags. The Agents panel shows what agents did.
    fn agent_queue(&self) -> Div {
        let Some((root, _)) = &self.project.source else {
            return div().child(note("Open a project to see its review flags."));
        };
        let loaded = crate::user_dirs::state()
            .context("No Steelgum state directory is available")
            .and_then(|state| {
                let worktree = root.canonicalize()?;
                Ok(crate::review_flags::list(&state, &worktree)?
                    .into_iter()
                    .filter(|flag| flag.resolution.is_none())
                    .collect::<Vec<_>>())
            });
        let flags = match loaded {
            Ok(loaded) => loaded,
            Err(error) => return div().child(note(ErrorChain(error.as_ref()).to_string())),
        };
        let mut panel = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(note(format!("Open review flags: {}", flags.len())));
        if flags.is_empty() {
            panel = panel.child(note("None. Use Flag for Review on an object to add one."));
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
        panel.child(note(
            "The Agents panel shows each agent's recent tool calls, the objects they touched and the images they rendered.",
        ))
    }

    fn save_agent_settings(&mut self, agents: AgentSettings, cx: &mut Context<Self>) {
        if self.settings.agents == agents {
            return;
        }
        let next = Settings {
            agents,
            ..self.settings.clone()
        };
        match Settings::path().and_then(|path| next.save(&path)) {
            Ok(()) => self.settings = next,
            Err(error) => self.status = Some(ErrorChain(error.as_ref()).to_string()),
        }
        cx.notify();
    }
}

/// A labelled Off and On choice that saves one agent setting.
fn on_off(
    label: &'static str,
    ids: [&'static str; 2],
    current: bool,
    apply: fn(&mut AgentSettings, bool),
    cx: &mut Context<ReviewWindow>,
) -> Div {
    let mut row = div().flex().gap(SPACE_1);
    for (id, value) in ids.into_iter().zip([false, true]) {
        let title = if value { "On" } else { "Off" };
        let toggled = if value == current {
            gpui::accesskit::Toggled::True
        } else {
            gpui::accesskit::Toggled::False
        };
        row = row.child(
            action(id, title, value == current)
                .aria_label(format!("{label}: {title}"))
                .aria_toggled(toggled)
                .on_click(cx.listener(move |view, _, _, cx| {
                    let mut next = view.settings.agents;
                    apply(&mut next, value);
                    view.save_agent_settings(next, cx);
                })),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(SPACE_1)
        .child(note(label))
        .child(row)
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

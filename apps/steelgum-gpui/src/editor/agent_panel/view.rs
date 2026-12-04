//! The Agents navigation section and the Agent Activity pane.

use gpui::{
    AnyElement, Context, Div, ObjectFit, SharedString, Stateful, div, img, prelude::*, px, rgb,
};

use super::super::ReviewWindow;
use crate::agent_activity::sessions::{self, AgentGroup, SessionGroup};
use crate::agent_activity::{Camera, Entry, Log};
use crate::ui::tokens::{
    ACCENT, BORDER, ERROR, MUTED, RADIUS_SMALL, SHELL, SIDEBAR_ROW_INSET, SPACE_1, SPACE_2, TEXT,
    TYPE_CAPTION, TYPE_CONTROL,
};
use crate::ui::{
    note, sidebar_action, sidebar_folder_item, sidebar_list, sidebar_note, text_tooltip,
};

/// Calls listed under an expanded row; the log keeps more.
const RECENT_CALLS: usize = 8;
const THUMBNAILS: usize = 4;

impl ReviewWindow {
    pub(in crate::editor) fn agents_navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let log = match &self.agents.log {
            None if self.project.source.is_none() => {
                return sidebar_note("Open a project to see what agents do in it.")
                    .into_any_element();
            }
            None => return sidebar_note("Reading agent activity…").into_any_element(),
            Some(Err(error)) => {
                return sidebar_note(error.clone())
                    .text_color(ERROR)
                    .into_any_element();
            }
            Some(Ok(log)) => std::sync::Arc::clone(log),
        };
        let groups = sessions::group(&log.entries);
        sidebar_list()
            .when(!self.settings.agents.mcp_enabled, |list| {
                list.child(sidebar_note(
                    "Agent access is off. Turn it on under Settings → Agent Access.",
                ))
            })
            .when(groups.is_empty(), |list| {
                list.child(sidebar_note(
                    "No agent activity yet. Calls that agents make through Steelgum's MCP tools appear here.",
                ))
            })
            .children(
                groups
                    .iter()
                    .map(|group| self.session_rows(&log, group, cx)),
            )
            .into_any_element()
    }

    fn session_rows(&self, log: &Log, group: &SessionGroup, cx: &mut Context<Self>) -> Div {
        let expanded = self.agents.expanded.contains(&group.key);
        let row = self.activity_row(
            &group.key,
            group.colour,
            (group.title.clone(), Some(group.detail.clone())),
            group.latest(),
            expanded,
            cx,
        );
        let mut rows = sidebar_list().child(row);
        if !expanded {
            return rows;
        }
        let mut children = sidebar_list().ml(SPACE_2);
        for agent in &group.agents {
            children = children.child(self.agent_rows(log, agent, cx));
        }
        // With labelled agents below, the session's own list holds its unlabelled calls.
        let own: Vec<&Entry> = group
            .entries
            .iter()
            .copied()
            .filter(|entry| group.agents.is_empty() || entry.session.agent.is_none())
            .collect();
        if !group.agents.is_empty() && !own.is_empty() {
            children = children.child(sidebar_note("Calls without an agent label"));
        }
        for entry in own.into_iter().take(RECENT_CALLS) {
            children = children.child(self.entry_card(log, entry, cx));
        }
        rows = rows.child(children);
        rows
    }

    fn agent_rows(&self, log: &Log, agent: &AgentGroup, cx: &mut Context<Self>) -> Div {
        let expanded = self.agents.expanded.contains(&agent.key);
        let row = self.activity_row(
            &agent.key,
            agent.colour,
            (agent.label.clone(), None),
            agent.latest(),
            expanded,
            cx,
        );
        sidebar_list().child(row).when(expanded, |rows| {
            rows.child(
                sidebar_list().ml(SPACE_2).children(
                    agent
                        .entries
                        .iter()
                        .take(RECENT_CALLS)
                        .map(|entry| self.entry_card(log, entry, cx)),
                ),
            )
        })
    }

    /// A session or agent row: its colour, name, the client and process
    /// below a session's name, its latest call and time.
    fn activity_row(
        &self,
        key: &str,
        colour: u32,
        (title, detail): (String, Option<String>),
        latest: &Entry,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let summary = format!("{} · {}", short_tool(&latest.tool), latest.summary);
        let content = div()
            .flex()
            .flex_col()
            .min_w_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACE_1)
                    .child(colour_dot(colour))
                    .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                    .child(note(clock(&latest.at)).flex_none()),
            )
            .when_some(detail.clone(), |content, detail| {
                content.child(note(detail).truncate())
            })
            .child(
                note(summary.clone())
                    .truncate()
                    .when(latest.error.is_some(), |line| line.text_color(ERROR)),
            );
        let toggle_key = key.to_owned();
        let click_key = key.to_owned();
        let handle = cx.entity().downgrade();
        sidebar_folder_item(
            SharedString::from(format!("agent-row-{key}")),
            SharedString::from(format!("agent-fold-{key}")),
            expanded,
            content,
            false,
            move |_, _, cx| {
                if let Some(view) = handle.upgrade() {
                    view.update(cx, |view, cx| view.toggle_agent_row(&toggle_key, cx));
                }
            },
        )
        .aria_label(format!("{title}: {summary}"))
        .tooltip(text_tooltip(match &detail {
            Some(detail) => format!("{title}\n{detail}\n{summary}"),
            None => format!("{title}\n{summary}"),
        }))
        .on_click(cx.listener(move |view, _, _, cx| view.toggle_agent_row(&click_key, cx)))
    }

    /// One call: time, tool, summary, the objects it named and its images.
    fn entry_card(&self, log: &Log, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let seq = entry.seq;
        let heading = match &entry.session.agent {
            Some(agent) => format!(
                "{} · {} · {agent}",
                clock(&entry.at),
                short_tool(&entry.tool)
            ),
            None => format!("{} · {}", clock(&entry.at), short_tool(&entry.tool)),
        };
        div()
            .id(SharedString::from(format!("agent-entry-{seq}")))
            .flex()
            .flex_col()
            .gap(px(2.))
            .py(SPACE_1)
            .pl(SIDEBAR_ROW_INSET)
            .border_l_2()
            .border_color(rgb(sessions::entry_colour(entry)))
            .cursor_pointer()
            .hover(|style| style.bg(SHELL))
            .tooltip(text_tooltip("Open this call"))
            .on_click(cx.listener(move |view, _, _, cx| view.open_agent_entry(seq, 0, cx)))
            .child(note(heading))
            .child(
                div()
                    .text_size(TYPE_CAPTION)
                    .text_color(if entry.error.is_some() { ERROR } else { TEXT })
                    .child(entry.summary.clone()),
            )
            .when(!entry.objects.is_empty(), |card| {
                card.child(self.object_chips(entry, cx))
            })
            .when(!entry.images.is_empty(), |card| {
                card.child(
                    div().flex().flex_wrap().gap(SPACE_1).children(
                        entry
                            .images
                            .iter()
                            .enumerate()
                            .take(THUMBNAILS)
                            .map(|(index, image)| {
                                div()
                                    .id(SharedString::from(format!("agent-thumb-{seq}-{index}")))
                                    .w(px(72.))
                                    .h(px(54.))
                                    .bg(SHELL)
                                    .rounded(RADIUS_SMALL)
                                    .border_1()
                                    .border_color(BORDER)
                                    .cursor_pointer()
                                    .hover(|style| style.border_color(ACCENT))
                                    .role(gpui::accesskit::Role::Button)
                                    .aria_label(format!("Show image {} larger", image.name))
                                    .tooltip(text_tooltip(image.name.clone()))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        cx.stop_propagation();
                                        view.open_agent_entry(seq, index, cx);
                                    }))
                                    .child(
                                        img(log.image_path(image))
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    )
                            }),
                    ),
                )
            })
            .into_any_element()
    }

    /// Object IDs as buttons that select the object when the open scene has it.
    fn object_chips(&self, entry: &Entry, cx: &mut Context<Self>) -> Div {
        let seq = entry.seq;
        div()
            .flex()
            .flex_wrap()
            .gap(SPACE_1)
            .children(entry.objects.iter().enumerate().map(|(index, id)| {
                let shown = self.agent_object_shown(entry.scene.as_deref(), id);
                let chip = div()
                    .id(SharedString::from(format!("agent-object-{seq}-{index}")))
                    .px(SPACE_1)
                    .rounded(RADIUS_SMALL)
                    .border_1()
                    .border_color(BORDER)
                    .text_size(TYPE_CAPTION)
                    .text_color(if shown { ACCENT } else { MUTED })
                    .child(id.clone());
                if !shown {
                    return chip
                        .tooltip(text_tooltip(format!("{id} is not in the open scene")))
                        .into_any_element();
                }
                let id = id.clone();
                chip.cursor_pointer()
                    .role(gpui::accesskit::Role::Button)
                    .aria_label(format!("Select {id}"))
                    .tooltip(text_tooltip(format!("Select {id}")))
                    .hover(|style| style.border_color(ACCENT))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        cx.stop_propagation();
                        view.select_agent_object(id.clone(), cx);
                    }))
                    .into_any_element()
            }))
    }

    /// The Agent Activity pane: one call with its image shown large.
    pub(in crate::editor) fn agent_entry_properties(&self, cx: &mut Context<Self>) -> AnyElement {
        let opened = self.agents.opened;
        let log = match &self.agents.log {
            Some(Ok(log)) => std::sync::Arc::clone(log),
            _ => return note("The agent activity log is not available.").into_any_element(),
        };
        let Some((entry, shown)) = opened.and_then(|(seq, image)| {
            Some((log.entries.iter().find(|entry| entry.seq == seq)?, image))
        }) else {
            return note("This call has left the activity log.").into_any_element();
        };
        let seq = entry.seq;
        let who = match &entry.session.agent {
            Some(agent) => format!("{agent} · {}", sessions::session_name(&entry.session)),
            None => sessions::session_name(&entry.session),
        };
        let image = entry.images.get(shown).or_else(|| entry.images.first());
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(SPACE_1)
                    .child(colour_dot(sessions::entry_colour(entry)))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(TYPE_CONTROL)
                            .child(who),
                    ),
            )
            .child(note(format!("{} · {}", entry.at, entry.tool)))
            .child(div().text_size(TYPE_CONTROL).child(entry.summary.clone()))
            .when_some(entry.error.clone(), |pane, error| {
                pane.child(div().text_size(TYPE_CAPTION).text_color(ERROR).child(error))
            })
            .when_some(entry.scene.as_ref(), |pane, scene| {
                pane.child(note(format!("Scene · {}", scene.display())))
            })
            .when(!entry.objects.is_empty(), |pane| {
                pane.child(note("Objects"))
                    .child(self.object_chips(entry, cx))
            })
            .when_some(image, |pane, image| {
                pane.child(
                    div()
                        .w_full()
                        .h(px(300.))
                        .overflow_hidden()
                        .bg(SHELL)
                        .rounded(RADIUS_SMALL)
                        .child(
                            img(log.image_path(image))
                                .size_full()
                                .object_fit(ObjectFit::Contain),
                        ),
                )
                .child(note(match &image.camera {
                    Some(camera) => format!("{} · {}", image.name, describe_camera(camera)),
                    None => format!("{} · camera pose not reported", image.name),
                }))
            })
            .when(entry.studio.is_some(), |pane| {
                let image = if shown < entry.images.len() { shown } else { 0 };
                pane.child(
                    crate::ui::action("agent-open-studio", "Look Around in Asset Studio", false)
                        .tooltip(text_tooltip(
                            "Show these models in the Asset Studio from this image's camera",
                        ))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            let mut arguments = serde_json::Map::new();
                            arguments.insert("seq".into(), serde_json::json!(seq));
                            arguments.insert("image".into(), serde_json::json!(image));
                            if let Err(error) = view.run_command(
                                "studio.open_agent_entry",
                                &arguments,
                                Some(window),
                                cx,
                            ) {
                                view.status = Some(format!("{error:#}"));
                            }
                            cx.notify();
                        })),
                )
            })
            .when(entry.images.len() > 1, |pane| {
                pane.child(div().flex().flex_wrap().gap(SPACE_1).children(
                    entry.images.iter().enumerate().map(|(index, other)| {
                        let selected = image.is_some_and(|image| image.file == other.file);
                        sidebar_action(
                            SharedString::from(format!("agent-image-{seq}-{index}")),
                            other.name.clone(),
                            selected,
                        )
                        .on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.open_agent_entry(seq, index, cx)
                            }),
                        )
                    }),
                ))
            })
            .when(entry.pruned_images > 0, |pane| {
                pane.child(note(format!(
                    "{} image(s) were removed to keep the activity log small.",
                    entry.pruned_images
                )))
            })
            .into_any_element()
    }
}

fn colour_dot(colour: u32) -> Div {
    div()
        .flex_none()
        .size(px(8.))
        .rounded_full()
        .bg(rgb(colour))
}

/// The time of day from an RFC 3339 timestamp.
fn clock(at: &str) -> String {
    at.get(11..19).unwrap_or(at).to_owned()
}

fn short_tool(tool: &str) -> &str {
    tool.strip_prefix("steelgum_").unwrap_or(tool)
}

fn describe_camera(camera: &Camera) -> String {
    let point = |[x, y, z]: [f32; 3]| format!("({x:.2}, {y:.2}, {z:.2})");
    let lens = match (camera.vertical_fov_degrees, camera.orthographic_height) {
        (Some(fov), _) => format!("{fov:.0}° vertical field of view"),
        (None, Some(height)) => format!("orthographic, {height:.2} m tall"),
        (None, None) => "no projection".to_owned(),
    };
    format!(
        "eye {} looking at {}, up {}, {lens}",
        point(camera.eye),
        point(camera.target),
        point(camera.up)
    )
}

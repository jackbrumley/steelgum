use crate::ui::tokens::{
    BORDER, ERROR, MUTED, RADIUS_SMALL, SPACE_1, SPACE_2, SPACE_3, TYPE_CAPTION, TYPE_CONTROL,
};
use crate::ui::{
    action, note, sidebar_command, sidebar_heading, sidebar_item, sidebar_list, sidebar_note,
    sidebar_scroll_list,
};
use gpui::{AnyElement, ClickEvent, Context, Window, div, prelude::*, px, relative, rgb};
use steelgum::review::ObjectChanges;

use super::{Job, ReviewWindow, RunState, Tool, matches_entry};
use crate::editor::object_groups::EntryKind;
use crate::editor::position_display::position_text;
use crate::editor::runner::scene_timeline::scene_timeline;
use crate::editor::{label, object_rename::object_label};
use crate::ui::tokens::SIDEBAR_CHILD_INDENT;

const BUILD_PROFILES: [(&str, bool, &str); 2] = [
    ("Debug", false, "Build faster for development and testing."),
    (
        "Release",
        true,
        "Build with optimizations for better game performance.",
    ),
];

impl ReviewWindow {
    pub(super) fn changes_navigation(&self, cx: &mut Context<Self>) -> AnyElement {
        let changes = self.project.review.changes();
        let query = self.child_query(Tool::Changes);
        sidebar_list()
            .child(sidebar_note(if self.project.source.is_some() {
                "HEAD → Working tree"
            } else {
                "Example comparison"
            }))
            .child(self.changed_files(&query, cx))
            .when(changes.is_empty(), |panel| {
                panel.child(sidebar_note("No scene changes."))
            })
            .child(
                sidebar_list().children(
                    changes
                        .iter()
                        .filter(|change| {
                            matches_entry(&self.object_title(&change.id), &change.id, &query)
                        })
                        .map(|change| {
                            self.object_row(&change.id, Some(change_kind(change.changes)), cx)
                        }),
                ),
            )
            .into_any_element()
    }

    pub(super) fn change_properties(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(properties) = self.changed_file_properties(cx) {
            return properties;
        }
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_2)
                    .mt(SPACE_2)
                    .pt(SPACE_3)
                    .border_t_1()
                    .border_color(BORDER)
                    .child(self.revision_details())
                    .child(div().flex().gap(SPACE_2).children(
                        [("Before", true), ("After", false)].map(|(title, before)| {
                            action(title, title, before == self.before)
                                .flex_1()
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.before = before;
                                    view.reveal_selected_object();
                                    cx.notify();
                                }))
                        }),
                    )),
            )
            .when(self.selected.is_some(), |panel| {
                panel.child(self.review_request_control(cx))
            })
            .into_any_element()
    }

    fn revision_details(&self) -> AnyElement {
        let Some(id) = self.selected.as_deref() else {
            return note("Select an object to review its changes.").into_any_element();
        };
        if !self
            .project
            .review
            .changes()
            .iter()
            .any(|change| change.id == id)
        {
            return note("The selected object has no changes.").into_any_element();
        }
        let (before, after) = (
            self.project.review.before().object(id),
            self.project.review.after().object(id),
        );
        let (before, after) = match (before, after) {
            (Some(before), Some(after)) => (before, after),
            (Some(_), None) => return note("Removed · only in Before").into_any_element(),
            (None, Some(_)) => return note("Added · only in After").into_any_element(),
            (None, None) => {
                return note("This object is absent from both revisions.").into_any_element();
            }
        };
        let vector = |[x, y, z]: [f32; 3]| format!("({x}, {y}, {z})");
        let collision = |solid| if solid { "Solid" } else { "Pass through" };
        let behavior = |value: &Option<steelgum::Behavior>| match value {
            Some(steelgum::Behavior::OpenDoorOnEnter { target, lift }) => {
                format!("Open {target} by {lift}")
            }
            Some(steelgum::Behavior::EnterScene { scene, arrival }) => {
                format!("Enter scene {scene} at {arrival}")
            }
            Some(steelgum::Behavior::Activate { target, on }) => {
                format!("Activate {target} on {on:?}")
            }
            None => "None".to_owned(),
        };
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(note(object_label(after)))
            .when(before.name != after.name, |panel| {
                panel.child(note(format!(
                    "Name · {} → {}",
                    object_label(before),
                    object_label(after)
                )))
            })
            .when(before.center != after.center, |panel| {
                panel.child(note(format!(
                    "Position · ({}) → ({})",
                    position_text(before.center),
                    position_text(after.center)
                )))
            })
            .when(before.size != after.size, |panel| {
                panel.child(note(format!(
                    "Size · {} → {}",
                    vector(before.size),
                    vector(after.size)
                )))
            })
            .when(before.solid != after.solid, |panel| {
                panel.child(note(format!(
                    "Collision · {} → {}",
                    collision(before.solid),
                    collision(after.solid)
                )))
            })
            .when(before.behavior != after.behavior, |panel| {
                panel.child(note(format!(
                    "Behavior · {} → {}",
                    behavior(&before.behavior),
                    behavior(&after.behavior)
                )))
            })
            .when(before.color != after.color, |panel| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(SPACE_2)
                        .text_size(TYPE_CAPTION)
                        .child(note("Colour"))
                        .child(swatch(before.color))
                        .child("→")
                        .child(swatch(after.color)),
                )
            })
            .into_any_element()
    }

    pub(super) fn scene_objects(
        &self,
        max_height: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let scene = self.scene_revision();
        let list = sidebar_scroll_list("objects-list", max_height)
            .track_focus(&self.objects_focus)
            .tab_index(0)
            .role(gpui::accesskit::Role::List)
            .aria_label("Scene objects")
            .track_scroll(&self.objects_scroll)
            .when(scene.objects().is_empty(), |pane| {
                pane.child(sidebar_note("No objects in this revision."))
            })
            .children(self.object_entries().into_iter().map(|entry| {
                let (row, depth) = match entry.kind {
                    EntryKind::Group {
                        expanded,
                        holds_selection,
                        depth,
                    } => (
                        self.group_row(&entry.id, (expanded, holds_selection), cx),
                        depth,
                    ),
                    EntryKind::Object { depth } => (self.object_row(&entry.id, None, cx), depth),
                };
                div()
                    .pl(SIDEBAR_CHILD_INDENT * depth as f32)
                    .child(row)
                    .into_any_element()
            }));
        sidebar_list()
            .when_some(self.add_box_button(cx), |pane, button| pane.child(button))
            .when_some(self.fold_controls(cx), |pane, controls| {
                pane.child(controls)
            })
            .child(list)
            .into_any_element()
    }

    pub(super) fn object_details(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let selection = self
            .selected
            .as_deref()
            .and_then(|id| self.scene_revision().object(id));
        let group = self
            .selected
            .as_deref()
            .and_then(|id| self.group_details(id, window, cx));
        let several = self.selection_details(cx);
        let multiple = several.is_some();
        let grouped = group.is_some();
        let selection = selection.filter(|_| !multiple);
        div()
            .flex_none()
            .border_t_1()
            .border_color(BORDER)
            .px(SPACE_3)
            .py(SPACE_2)
            .when_some(selection, |pane, object| {
                pane.child(
                    div()
                        .truncate()
                        .text_size(TYPE_CONTROL)
                        .child(object_label(object)),
                )
                .when_some(object.behavior.as_ref(), |pane, behavior| match behavior {
                    steelgum::Behavior::OpenDoorOnEnter { target, .. }
                    | steelgum::Behavior::Activate { target, .. } => {
                        let target = (self.project.review.after().label_of(*target))
                            .map_or_else(|| target.to_string(), str::to_owned);
                        pane.child(note("Amber outlines show the trigger volume and target."))
                            .child(
                                action(
                                    "inspect-behavior-target",
                                    format!("Inspect {}", self.object_title(&target)),
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |view, _, _, cx| view.select_object(target.clone(), cx),
                                )),
                            )
                    }
                    steelgum::Behavior::EnterScene { scene, arrival } => {
                        let (scene, arrival) = (*scene, *arrival);
                        pane.child(
                            action("jump-to-arrival", "Open Destination", false).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.open_exit_destination(scene, arrival, cx);
                                }),
                            ),
                        )
                    }
                })
                .when_some(
                    self.object_gameplay_bindings(&object.id),
                    |pane, bindings| pane.child(bindings),
                )
                .child(self.scene_authoring_panel(object, window, cx))
                .when_some(self.object_group_controls(cx), |pane, controls| {
                    pane.child(controls)
                })
                .when_some(self.rename_field(&object.id, window, cx), |pane, input| {
                    pane.child(input)
                })
                .when_some(self.rename_control(cx), |pane, control| pane.child(control))
                .when_some(self.references_control(&object.id, cx), |pane, control| {
                    pane.child(control)
                })
                .when_some(self.open_scene_button(cx), |pane, button| {
                    pane.child(div().mt(SPACE_2).child(button))
                })
                .when(
                    self.project
                        .review
                        .changes()
                        .iter()
                        .any(|change| change.id == object.id),
                    |pane| {
                        pane.child(
                            action("compare-selection", "Compare Changes", false)
                                .mt(SPACE_2)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.show_tool(Tool::Changes);
                                    view.watch_project_changes(cx);
                                    cx.notify();
                                })),
                        )
                    },
                )
                .child(self.review_request_control(cx))
            })
            .when_some(group, |pane, group| pane.child(group))
            .when_some(several, |pane, several| pane.child(several))
            .when(selection.is_none() && !grouped && !multiple, |pane| {
                let other = if self.before {
                    self.project.review.after()
                } else {
                    self.project.review.before()
                };
                if let Some(object) = self.selected.as_deref().and_then(|id| other.object(id)) {
                    let (status, button) = if self.before {
                        ("Added · only in After", "Show After")
                    } else {
                        ("Removed · only in Before", "Show Before")
                    };
                    pane.child(
                        div()
                            .truncate()
                            .text_size(TYPE_CONTROL)
                            .child(object_label(object)),
                    )
                    .child(note(status))
                    .child(
                        action("show-object-revision", button, false)
                            .mt(SPACE_2)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.before = !view.before;
                                view.reveal_selected_object();
                                cx.notify();
                            })),
                    )
                } else {
                    pane.child(note("Select an object to see its dimensions."))
                }
            })
            .into_any_element()
    }

    pub(in crate::editor) fn scene_revision(&self) -> &steelgum::Scene {
        if self.before {
            self.project.review.before()
        } else {
            self.project.review.after()
        }
    }

    pub(in crate::editor) fn object_title(&self, id: &str) -> String {
        if let Some(group) = self.scene_revision().group(id) {
            return group.name.clone();
        }
        self.scene_revision()
            .object(id)
            .or_else(|| self.project.review.after().object(id))
            .or_else(|| self.project.review.before().object(id))
            .map_or_else(|| label(id), object_label)
    }

    fn object_row(&self, id: &str, detail: Option<String>, cx: &mut Context<Self>) -> AnyElement {
        let editable = detail.is_none();
        let title = self.object_title(id);
        let id = id.to_owned();
        let tool = if editable {
            Tool::Objects
        } else {
            Tool::Changes
        };
        let active = self.tool == Some(tool)
            && (self.selected.as_deref() == Some(&id) || self.extra_selection.contains(&id));
        let tooltip = detail
            .as_ref()
            .map_or_else(|| title.clone(), |detail| format!("{title} · {detail}"));
        sidebar_item(
            gpui::SharedString::from(format!("object-{id}")),
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(SPACE_1)
                .child(div().flex_1().min_w_0().truncate().child(title))
                .when_some(detail, |row, detail| {
                    row.child(note(detail).flex_none().max_w(relative(0.45)).truncate())
                }),
            active,
        )
        .tooltip(crate::ui::text_tooltip(tooltip))
        .tab_stop(self.menu_open)
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            view.show_tool(tool);
            if editable && event.modifiers().shift {
                view.toggle_selection(id.clone(), cx);
            } else {
                view.select_object(id.clone(), cx);
            }
            if editable {
                view.objects_focus.focus(window, cx);
            }
        }))
        .into_any_element()
    }

    pub(super) fn build(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut pane = sidebar_list();
        if self.project.can_build() {
            pane = pane
                .child(sidebar_note("Target · This computer"))
                .children(BUILD_PROFILES.into_iter().enumerate().map(
                    |(index, (title, release, hint))| {
                        sidebar_item(title, title, self.release == release)
                            .track_focus(&self.build_profile_focus[index])
                            .tab_stop(self.expanded_tool == Some(Tool::Build))
                            .aria_description(hint)
                            .on_hover(cx.listener(move |view, hovered, _, cx| {
                                if view.expanded_tool != Some(Tool::Build) {
                                    return;
                                }
                                if *hovered {
                                    view.hovered_build_profile = Some(index);
                                } else if view.hovered_build_profile == Some(index) {
                                    view.hovered_build_profile = None;
                                }
                                cx.notify();
                            }))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if !view.run_state.busy() {
                                    view.release = release;
                                    cx.notify();
                                }
                            }))
                    },
                ))
                .child(
                    sidebar_command("run-build", "Build", false)
                        .on_click(cx.listener(|view, _, _, cx| view.run_game(Job::Build, cx))),
                );
        } else if !self.project.can_run() {
            pane = pane.child(sidebar_note(
                "Declare a Cargo runner in steelgum.json to build and play this project.",
            ));
        } else {
            pane = pane.child(sidebar_note("The bundled game is ready to play."));
        }
        if let RunState::Running(job) = self.run_state {
            let title = match job {
                Job::Build => "Cancel Build",
                Job::Play => "Stop Play",
                Job::Playtest => "Cancel Playtest",
            };
            pane = pane.child(
                sidebar_command("stop-job", title, false)
                    .on_click(cx.listener(|view, _, _, cx| view.cancel_job(cx))),
            );
        }
        if matches!(self.run_state, RunState::Running(Job::Play)) {
            pane = pane.child(
                sidebar_command("restart-game", "Restart Play", false)
                    .on_click(cx.listener(|view, _, _, cx| view.restart_game(cx))),
            );
        }
        if let Some(playtests) = self.playtest_controls(cx) {
            pane = pane.child(playtests);
        }
        if let Some(timeline) = scene_timeline("Play timeline", &self.live_scene_events(), cx) {
            pane = pane.child(timeline);
        }
        if !self.play_panel_visible() && !self.play_panel.last_log.is_empty() {
            pane =
                pane.child(self.session_log_panel("Last play log", &self.play_panel.last_log, cx));
        }
        if let Some(log) = self.session_log() {
            pane = pane.child(self.session_log_panel("Session log", &log, cx));
        }
        if let Some(progress) = &self.job_progress {
            pane = pane.child(sidebar_note(progress.clone()));
        }
        pane.when_some(self.run_state.message(), |pane, status| {
            pane.child(sidebar_note(status.to_owned()).text_color(
                if matches!(self.run_state, RunState::Finished(Err(_))) {
                    ERROR
                } else {
                    MUTED
                },
            ))
        })
        .into_any_element()
    }

    fn session_log_panel(
        &self,
        title: &'static str,
        log: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        sidebar_list()
            .child(sidebar_heading(title))
            .children(log.lines().enumerate().map(|(index, line)| {
                if let Some((id, target)) = trigger_event(line)
                    && self.project.review.after().object(id).is_some()
                {
                    let id = id.to_owned();
                    return sidebar_command(
                        (title, index),
                        div().truncate().child(format!(
                            "{} opened {}",
                            self.object_title(&id),
                            self.object_title(target)
                        )),
                        false,
                    )
                    .tooltip(crate::ui::text_tooltip(format!("Inspect trigger · {id}")))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.before = false;
                        view.show_tool(Tool::Objects);
                        view.select_object(id.clone(), cx);
                    }))
                    .into_any_element();
                }
                sidebar_note(line.to_owned()).into_any_element()
            }))
    }

    pub(super) fn build_profile_hint(&self, window: &Window) -> Option<&'static str> {
        if self.expanded_tool != Some(Tool::Build) || !self.menu_open || !self.project.can_build() {
            return None;
        }
        let index = if window.last_input_was_keyboard() {
            self.build_profile_focus
                .iter()
                .position(|focus| focus.is_focused(window))
        } else {
            self.hovered_build_profile
        }?;
        Some(BUILD_PROFILES[index].2)
    }
}

fn change_kind(changes: ObjectChanges) -> String {
    match changes {
        ObjectChanges::Added => "Added".into(),
        ObjectChanges::Removed => "Removed".into(),
        ObjectChanges::Modified {
            name,
            color,
            center,
            size,
            solid,
            behavior,
        } => [
            (name, "Name"),
            (color, "Colour"),
            (center, "Position"),
            (size, "Size"),
            (solid, "Collision"),
            (behavior, "Behavior"),
        ]
        .into_iter()
        .filter_map(|(changed, label)| changed.then_some(label))
        .collect::<Vec<_>>()
        .join(", "),
    }
}

fn swatch([r, g, b]: [u8; 3]) -> impl IntoElement {
    let color = u32::from_be_bytes([0, r, g, b]);
    div()
        .flex()
        .items_center()
        .gap(SPACE_1)
        .child(div().size(px(10.)).rounded(RADIUS_SMALL).bg(rgb(color)))
        .child(format!("#{color:06X}"))
}

fn trigger_event(line: &str) -> Option<(&str, &str)> {
    let (trigger, target) = line.strip_prefix("Trigger ")?.split_once(" opened ")?;
    let valid = |id: &str| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    };
    (valid(trigger) && valid(target)).then_some((trigger, target))
}

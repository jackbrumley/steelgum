use gpui::{
    AnyElement, Context, Div, KeyDownEvent, MouseButton, Window, deferred, div, prelude::*, px,
};
use steelgum::project::BundledRunner;

use crate::editor::{projects::ProjectAction, runner::door_game_available, starter};
use crate::ui::tokens::{
    BORDER, ERROR, PANEL, RADIUS_CONTROL, SPACE_1, SPACE_2, SPACE_3, SPACE_4, TEXT, TYPE_CONTROL,
    TYPE_TITLE, WEIGHT_HEADING,
};
use crate::ui::{Icon, LineInput, action, note, primary_button, sidebar_action, text_tooltip};

use super::{ReviewWindow, Tool};
use steelgum_platform::error_chain::ErrorChain;

impl ReviewWindow {
    pub(super) fn project_menu(&self, cx: &mut Context<Self>) -> Div {
        let open = self.projects.menu_open;
        let name = if self.projects.closed {
            "Project"
        } else {
            &self.project.name
        };
        let trigger = div()
            .flex()
            .items_center()
            .gap(SPACE_2)
            .child(div().max_w(px(220.)).truncate().child(name.to_owned()))
            .child(Icon::ChevronDown.element(TEXT));
        div()
            .relative()
            .flex_none()
            .child(
                action("project-menu", trigger, open)
                    .track_focus(&self.projects.menu_focus)
                    .aria_label(format!("Project menu: {name}"))
                    .aria_expanded(open)
                    .on_click(
                        cx.listener(|view, _, window, cx| view.toggle_project_menu(window, cx)),
                    ),
            )
            .when(open, |anchor| {
                anchor.child(deferred(self.project_dropdown(cx)).with_priority(1))
            })
    }

    fn project_dropdown(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let closed = self.projects.closed;
        let busy = self.project_busy();
        div()
            .id("project-dropdown")
            .absolute()
            .top(px(36.))
            .left_0()
            .w(px(288.))
            .max_h(px(425.))
            .overflow_y_scroll()
            .occlude()
            .p(SPACE_2)
            .bg(PANEL)
            .border_1()
            .border_color(BORDER)
            .rounded(RADIUS_CONTROL)
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .on_mouse_down_out(cx.listener(|view, event: &gpui::MouseDownEvent, _, cx| {
                // The trigger above the popup handles its own toggle.
                if event.button == MouseButton::Left && event.position.y >= super::TOOLBAR_HEIGHT {
                    view.projects.menu_open = false;
                    cx.notify();
                }
            }))
            .when(!closed, |menu| {
                menu.child(
                    sidebar_action("project-settings", "Project Settings", false).on_click(
                        cx.listener(|view, _, window, cx| {
                            view.open_project_settings();
                            view.projects.input_focus[0].focus(window, cx);
                            cx.notify();
                        }),
                    ),
                )
            })
            .when(!busy, |menu| {
                menu.child(
                    sidebar_action("new-project", "New Project…", false).on_click(
                        cx.listener(|view, _, window, cx| view.begin_starter(window, cx)),
                    ),
                )
                .child(project_item(
                    "open-project",
                    "Open Project…",
                    ProjectAction::Open,
                    cx,
                ))
                .when(!closed, |menu| {
                    menu.child(project_item(
                        "close-project",
                        "Close Project",
                        ProjectAction::Close,
                        cx,
                    ))
                })
                .when(closed, |menu| {
                    menu.child(project_item(
                        "open-example",
                        "Open Door Game Example",
                        ProjectAction::Example,
                        cx,
                    ))
                })
                .child(self.recent_projects(cx))
            })
            .when(busy, |menu| {
                menu.child(note(
                    "Project switching is available when the current operation finishes.",
                ))
            })
            .when(!closed && self.project.source.is_some(), |menu| {
                menu.child(
                    sidebar_action("reload-project", "Reload from Disk", false).on_click(
                        cx.listener(|view, _, window, cx| {
                            view.projects.menu_open = false;
                            view.projects.menu_focus.focus(window, cx);
                            view.refresh(cx);
                        }),
                    ),
                )
            })
    }

    fn recent_projects(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .when(!self.projects.recent.is_empty(), |list| {
                list.child(note("Recent Projects").px(SPACE_2)).children(
                    self.projects
                        .recent
                        .iter()
                        .enumerate()
                        .map(|(index, entry)| {
                            let display_path = entry.worktree.display().to_string();
                            let entry = entry.clone();
                            sidebar_action(
                                ("recent-project", index),
                                div()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_start()
                                    .child(div().w_full().truncate().child(entry.label()))
                                    .child(note(display_path.clone()).w_full().truncate()),
                                false,
                            )
                            .tooltip(text_tooltip(display_path))
                            .on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.project_action(
                                        ProjectAction::Recent(entry.clone()),
                                        window,
                                        cx,
                                    )
                                },
                            ))
                        }),
                )
            })
            .when_some(self.projects.recent_issue.as_ref(), |list, issue| {
                list.child(note(issue.clone()))
            })
    }

    pub(super) fn welcome(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(360.))
                    .max_w_full()
                    .p(SPACE_4)
                    .flex()
                    .flex_col()
                    .gap(SPACE_3)
                    .child(
                        div()
                            .text_size(TYPE_TITLE)
                            .font_weight(WEIGHT_HEADING)
                            .child("Open a project"),
                    )
                    .when(!self.loading, |panel| {
                        panel
                            .child(
                                div()
                                    .flex()
                                    .gap(SPACE_2)
                                    .child(primary_button("welcome-new", "New Project…").on_click(
                                        cx.listener(|view, _, window, cx| {
                                            view.begin_starter(window, cx)
                                        }),
                                    ))
                                    .child(
                                        action("welcome-open", "Open Project…", false).on_click(
                                            cx.listener(|view, _, window, cx| {
                                                view.project_action(ProjectAction::Open, window, cx)
                                            }),
                                        ),
                                    ),
                            )
                            .child(self.recent_projects(cx))
                            .child(project_item(
                                "welcome-example",
                                "Open Door Game Example",
                                ProjectAction::Example,
                                cx,
                            ))
                    }),
            )
    }

    pub(super) fn project_settings(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let source = self.project.source.as_ref();
        let manifest = self.project.manifest.as_ref();
        div()
            .flex()
            .flex_col()
            .gap(SPACE_3)
            .when_some(source, |panel, (root, _)| {
                panel.child(property("Project folder", root.display().to_string()))
            })
            .when_some(self.projects.settings.as_ref(), |panel, draft| {
                let fields = [
                    ("project-display-name", "Display name"),
                    ("project-starting-scene", "Starting scene"),
                    ("project-assets-directory", "Assets folder"),
                ];
                panel
                    .children(fields.into_iter().enumerate().map(|(index, (id, label))| {
                        div()
                            .flex()
                            .flex_col()
                            .gap(SPACE_1)
                            .child(note(label))
                            .child(self.project_field(
                                index,
                                id,
                                label,
                                &draft.fields[index],
                                window,
                                cx,
                            ))
                            .when(index == 2, |field| {
                                field.child(note("Leave blank to use the default assets folder."))
                            })
                    }))
                    .when(!self.project_busy(), |panel| {
                        panel
                            .when(draft.dirty(), |panel| {
                                panel.child(
                                    primary_button("save-project-settings", "Save").on_click(
                                        cx.listener(|view, _, window, cx| {
                                            view.workspace_focus.focus(window, cx);
                                            view.save_settings(cx);
                                        }),
                                    ),
                                )
                            })
                            .child(action("cancel-project-settings", "Cancel", false).on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.projects.settings = None;
                                    view.workspace_focus.focus(window, cx);
                                    cx.notify();
                                }),
                            ))
                    })
                    .when(self.projects.saving(), |panel| {
                        panel.child(note("Saving settings…"))
                    })
                    .when_some(draft.issue.as_ref(), |panel, issue| {
                        panel.child(note(issue.clone()).text_color(ERROR))
                    })
            })
            .when(self.projects.settings.is_none(), |panel| {
                panel
                    .child(property("Display name", self.project.name.clone()))
                    .when_some(source, |panel, (_, scene)| {
                        panel.child(property("Starting scene", scene.display().to_string()))
                    })
                    .when_some(manifest, |panel, manifest| {
                        panel.child(property(
                            "Assets folder",
                            manifest.assets.as_deref().map_or_else(
                                || "assets (default)".to_owned(),
                                |path| path.display().to_string(),
                            ),
                        ))
                    })
                    .when(
                        manifest.is_some() && source.is_some() && !self.project_busy(),
                        |panel| {
                            panel.child(action("edit-project-settings", "Edit", false).on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.reset_project_settings();
                                    view.projects.input_focus[0].focus(window, cx);
                                    cx.notify();
                                }),
                            ))
                        },
                    )
            })
            .when_some(self.project_gameplay_bindings(cx), |panel, bindings| {
                panel.child(bindings)
            })
            .child(property(
                "Runner",
                match manifest {
                    Some(manifest)
                        if matches!(manifest.bundled_runner, Some(BundledRunner::DoorGame)) =>
                    {
                        "Door Game player".to_owned()
                    }
                    Some(manifest) => manifest.runner.as_ref().map_or_else(
                        || "None".to_owned(),
                        |runner| format!("{} · {}", runner.binary, runner.manifest.display()),
                    ),
                    None if source.is_none() => "Door Game player".to_owned(),
                    None => "Legacy worktree".to_owned(),
                },
            ))
            .into_any_element()
    }

    pub(super) fn starter_settings(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let available = door_game_available();
        let Some(name) = self.projects.starter.as_ref() else {
            return note("Choose New Project to set up a project.").into_any_element();
        };
        let folder = starter::folder_name(name.text());
        let valid = folder.is_ok();
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(property("Template", "Door Game".to_owned()))
            .child(note("A playable room with a pressure plate and a door."))
            .child(note("Project name"))
            .child(self.project_field(0, "starter-project-name", "Project name", name, window, cx))
            .when_some(folder.as_ref().ok(), |panel, folder| {
                panel.child(property("New folder", folder.clone()))
            })
            .when_some(folder.err(), |panel, error| {
                panel.child(note(ErrorChain(error.as_ref()).to_string()))
            })
            .when(!available, |panel| {
                panel.child(note("The Door Game player is unavailable."))
            })
            .when(available && valid && !self.project_busy(), |panel| {
                panel.child(
                    primary_button("create-project", "Choose Location…").on_click(
                        cx.listener(|view, _, window, cx| view.create_starter(window, cx)),
                    ),
                )
            })
            .into_any_element()
    }

    fn project_field(
        &self,
        index: usize,
        id: &'static str,
        label: &'static str,
        name: &LineInput,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        name.element(
            (id, label),
            &self.projects.input_focus[index],
            !self.loading,
            window,
            cx,
            move |view| match view.tool {
                Some(Tool::Project) => view
                    .projects
                    .settings
                    .as_mut()
                    .map(|draft| &mut draft.fields[index]),
                Some(Tool::Starter) => view.projects.starter.as_mut(),
                _ => None,
            },
        )
    }

    fn create_starter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.projects.starter.as_ref().map(LineInput::text) else {
            return;
        };
        if door_game_available() && starter::folder_name(name).is_ok() {
            self.project_action(ProjectAction::Create(name.to_owned()), window, cx);
        }
    }

    pub(super) fn handle_project_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        if self.projects.menu_open && stroke.key == "escape" {
            self.projects.menu_open = false;
            self.projects.menu_focus.focus(window, cx);
            cx.notify();
            return true;
        }
        if self.project_busy() {
            return false;
        }
        let Some(index) = self
            .projects
            .input_focus
            .iter()
            .position(|focus| focus.is_focused(window))
        else {
            return false;
        };
        let input = match self.tool {
            Some(Tool::Project) => self
                .projects
                .settings
                .as_mut()
                .map(|draft| &mut draft.fields[index]),
            Some(Tool::Starter) => self.projects.starter.as_mut(),
            _ => None,
        };
        let Some(input) = input else {
            return false;
        };
        match stroke.key.as_str() {
            "escape" => {
                let closing = self.tool;
                if closing == Some(Tool::Project) {
                    self.projects.settings = None;
                } else {
                    self.close_properties();
                    self.projects.starter = None;
                    self.closing_pane = None;
                }
                self.projects.menu_focus.focus(window, cx);
            }
            "enter" if self.tool == Some(Tool::Starter) => self.create_starter(window, cx),
            "enter" => self.save_settings(cx),
            _ => {
                if !input.handle_key(stroke, cx) {
                    return false;
                }
            }
        }
        cx.notify();
        true
    }
}

fn property(label: &'static str, value: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(SPACE_1)
        .child(note(label))
        .child(div().text_size(TYPE_CONTROL).child(value))
}

fn project_item(
    id: &'static str,
    label: &'static str,
    action: ProjectAction,
    cx: &mut Context<ReviewWindow>,
) -> gpui::Stateful<Div> {
    sidebar_action(id, label, false).on_click(
        cx.listener(move |view, _, window, cx| view.project_action(action.clone(), window, cx)),
    )
}

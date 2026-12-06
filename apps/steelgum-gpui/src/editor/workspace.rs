use super::{Job, ReviewWindow, RunState};
use crate::live_bridge::EditorPanel;
use crate::ui::tokens::{
    BORDER, ERROR, MUTED, ON_ACCENT, PANE_SPRING, PANEL, SHELL, SPACE_1, SPACE_2, SPACE_3, SPACE_4,
    TEXT, TOOLBAR, TOOLBAR_HEIGHT, TYPE_CONTROL, TYPE_HEADING, WEIGHT_HEADING,
};
use crate::ui::{Icon, action, icon_button, primary_button};
use gpui::{
    AnimationExt as _, AnyElement, Context, Div, KeyDownEvent, Render, SpringAnimation,
    SpringConfig, Window, div, prelude::*, px,
};

mod app_settings;
#[cfg(test)]
mod capability_coverage;
mod command_palette;
pub(super) mod commands;
mod external_preview;
mod navigation;
mod panels;
mod play_session;
mod project_controls;
mod projects;
mod scene;
mod tool;
mod warnings;

pub(super) use app_settings::SettingsPage;
pub(super) use command_palette::CommandPalette;
pub(super) use navigation::Sidebar;
pub(super) use play_session::PlayPanel;
pub(super) use project_controls::ProjectControls;
pub(super) use tool::Tool;

pub(super) const PANE_WIDTH: f32 = 258.;

impl ReviewWindow {
    pub(super) fn show_tool(&mut self, tool: Tool) {
        self.expand_tool(Some(tool.section()));
        if !matches!(
            tool,
            Tool::Build
                | Tool::Scenes
                | Tool::Settings
                | Tool::Warnings
                | Tool::Agents
                | Tool::AssetStudio
        ) {
            self.tool = Some(tool);
            self.closing_pane = None;
            self.reveal_selected_object();
        }
    }

    pub(super) fn close_properties(&mut self) {
        self.pending_deletion = None;
        if let Some(tool) = self.tool.take() {
            if tool == Tool::SceneDraft {
                self.clear_scene_file_draft();
            }
            if tool == Tool::Ui && !self.definitions.writing {
                self.close_screen_draft();
            }
            if tool == Tool::Project && !self.projects.saving() {
                self.projects.settings = None;
            }
            self.closing_pane = Some(tool);
        }
    }

    pub(in crate::editor) fn deselect_object(&mut self) {
        self.scene_event_marker = None;
        self.extra_selection.clear();
        if self.selected.take().is_none() {
            return;
        }
        self.focus = false;
        self.viewport.reset_pan();
        self.clear_scene_draft();
        self.rename = None;
        self.review_draft = Default::default();
    }

    pub(super) fn expand_tool(&mut self, tool: Option<Tool>) {
        if self.expanded_tool != tool {
            self.hovered_build_profile = None;
            // Switching sections keeps the selection and the camera, so a
            // person or agent can open another panel without losing the view.
            self.close_properties();
            self.expanded_tool = tool;
        }
    }

    fn activate_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.expanded_tool == Some(tool) {
            self.expand_tool(None);
            cx.notify();
        } else {
            self.open_navigation_tool(tool, cx);
        }
    }

    fn open_navigation_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.expand_tool(Some(tool));
        match tool {
            Tool::Assets => self.refresh_assets(cx),
            Tool::Scenes => self.refresh_scenes(cx),
            Tool::Changes => self.watch_project_changes(cx),
            Tool::Build => self.refresh_playtests(cx),
            Tool::AssetStudio => self.open_asset_studio(cx),
            _ => {}
        }
        cx.notify();
    }

    fn select_from_viewport(&mut self, id: Option<String>, extend: bool, cx: &mut Context<Self>) {
        if extend && id.is_none() {
            // A Shift+click on empty space keeps the selection.
            return;
        }
        let Some(id) = id else {
            if matches!(self.tool, Some(Tool::Objects | Tool::Changes)) {
                self.close_properties();
            }
            self.deselect_object();
            cx.notify();
            return;
        };
        let changed = self
            .project
            .review
            .changes()
            .iter()
            .any(|change| change.id == id);
        self.show_tool(if self.expanded_tool == Some(Tool::Changes) && changed {
            Tool::Changes
        } else {
            Tool::Objects
        });
        if extend {
            self.toggle_selection(id, cx);
        } else {
            self.select_object(id, cx);
        }
    }

    pub(super) fn select_object(&mut self, id: String, cx: &mut Context<Self>) {
        self.scene_event_marker = None;
        self.extra_selection.clear();
        if self.selected.as_ref() != Some(&id) {
            if self.focus {
                self.viewport.reset_pan();
            }
            self.selected = Some(id);
            self.clear_scene_draft();
            self.rename = None;
            self.review_draft = Default::default();
        }
        self.clear_changed_file();
        // An explicit selection shows the item even in a group folded around it.
        self.reveal_selection(true);
        cx.notify();
    }

    fn matching_tools(&self) -> impl Iterator<Item = Tool> + '_ {
        let query = self.search.trim().to_lowercase();
        [
            Tool::Scenes,
            Tool::Objects,
            Tool::Warnings,
            Tool::Assets,
            Tool::AssetStudio,
            Tool::Changes,
            Tool::Ui,
            Tool::Build,
            Tool::Agents,
            Tool::Settings,
        ]
        .into_iter()
        .filter(|tool| !self.projects.closed || *tool == Tool::Settings)
        .filter(move |tool| {
            tool.label().to_lowercase().contains(&query) || self.has_nested_match(*tool, &query)
        })
    }

    fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = true;
        self.search_focus.focus(window, cx);
        cx.notify();
    }

    fn handle_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.handle_palette_key(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if let Some(command) = commands::for_shortcut(&event.keystroke, true)
            && self.invoke_command(command.id, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.handle_scene_file_key(event, window, cx)
            || self.handle_project_key(event, window, cx)
            || self.handle_screen_key(event, window, cx)
            || self.handle_menu_key(event, window, cx)
            || self.handle_object_key(event, window, cx)
            || self.handle_review_key(event, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        let stroke = &event.keystroke;
        if !self.search_focus.is_focused(window)
            && let Some(command) = commands::for_shortcut(stroke, false)
            && self.invoke_command(command.id, window, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.menu_open && self.search_focus.is_focused(window) {
            match stroke.key.as_str() {
                "escape" => {
                    self.search.clear();
                    self.workspace_focus.focus(window, cx);
                }
                "enter" => {
                    let first = self.matching_tools().next();
                    if let Some(tool) = first {
                        self.activate_search_result(tool, cx);
                        self.workspace_focus.focus(window, cx);
                    }
                }
                "tab" => return,
                "backspace" => {
                    self.search.pop();
                }
                "a" if stroke.modifiers.control || stroke.modifiers.platform => self.search.clear(),
                _ if !stroke.modifiers.control && !stroke.modifiers.platform => {
                    if let Some(text) = &stroke.key_char
                        && self.search.len() < 128
                        && !text.chars().any(char::is_control)
                    {
                        self.search.push_str(text);
                    }
                }
                _ => return,
            }
            if !self.search.trim().is_empty() {
                self.load_assets_for_search(cx);
                self.load_scenes_for_search(cx);
                self.watch_project_changes(cx);
            }
            cx.notify();
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let playing = matches!(self.run_state, RunState::Running(Job::Play));
        bar()
            .h(TOOLBAR_HEIGHT)
            .child(
                icon_button(
                    "menu",
                    Icon::Menu,
                    "Toggle tool menu",
                    self.menu_open,
                    false,
                )
                .aria_expanded(self.menu_open)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.menu_open = !view.menu_open;
                    if !view.menu_open {
                        view.hovered_tool = None;
                        if view.search_focus.is_focused(window) {
                            view.workspace_focus.focus(window, cx);
                        }
                    }
                    cx.notify();
                })),
            )
            .child(
                div()
                    .font_weight(WEIGHT_HEADING)
                    .text_size(TYPE_HEADING)
                    .child("Steelgum"),
            )
            .child(div().ml(SPACE_2).h(px(18.)).w(px(1.)).bg(BORDER))
            .child(self.project_menu(cx))
            .when_some(self.scene_history_buttons(cx), |row, history| {
                row.child(history)
            })
            .child(div().flex_1())
            .when(!self.projects.closed, |bar| {
                bar.child(
                    action(
                        "build-game",
                        "Build Game",
                        self.expanded_tool == Some(Tool::Build),
                    )
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.invoke_command("panel.build", window, cx);
                    })),
                )
                .when(self.alternate_scene() && !self.run_state.busy(), |bar| {
                    bar.child(
                        action("play-current-scene", "Play Scene", false)
                            .tooltip(crate::ui::text_tooltip("Play the scene open in the editor"))
                            .on_click(cx.listener(|view, _, window, cx| {
                                view.invoke_command("game.play_scene", window, cx);
                            })),
                    )
                })
                .child(
                    primary_button(
                        "play",
                        if playing {
                            Icon::Stop.label("Stop", ON_ACCENT)
                        } else {
                            Icon::Play.label(
                                if self.alternate_scene() {
                                    "Play from Start"
                                } else {
                                    "Play"
                                },
                                ON_ACCENT,
                            )
                        },
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.invoke_command(
                            if playing { "game.stop" } else { "game.play" },
                            window,
                            cx,
                        );
                    })),
                )
            })
            .when(playing, |row| {
                row.child(
                    action("restart-play", "Restart", false).on_click(cx.listener(
                        |view, _, window, cx| {
                            view.invoke_command("game.restart", window, cx);
                        },
                    )),
                )
            })
    }

    /// Properties float over the content, so opening them never resizes it.
    /// Navigation still takes its own width.
    pub(super) fn properties_overlay(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .right_0()
            .flex()
            .occlude()
            .on_children_prepainted(self.panel_bounds.child_recorder(EditorPanel::Properties, 0))
            .child(self.pane(window, cx))
            .into_any_element()
    }

    fn pane(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let tool = self.tool.or(self.closing_pane);
        let width = self.sidebar_width(Sidebar::Properties, window);
        let content = div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .bg(PANEL)
            .border_l_1()
            .border_color(BORDER)
            .flex()
            .flex_col()
            .when_some(tool, |pane, tool| {
                let scroll = |content: AnyElement| {
                    div()
                        .id(tool.label())
                        .min_h_0()
                        .flex_1()
                        .overflow_y_scroll()
                        .p(SPACE_3)
                        .child(content)
                        .into_any_element()
                };
                pane.child(
                    bar()
                        .child(div().flex_1().font_weight(WEIGHT_HEADING).child(
                            if tool == Tool::Ui {
                                self.screen_title().to_owned()
                            } else {
                                tool.label().to_owned()
                            },
                        ))
                        .child(
                            icon_button(
                                "close-pane",
                                Icon::Close,
                                "Close properties",
                                false,
                                false,
                            )
                            .tab_stop(self.tool.is_some())
                            .on_click(cx.listener(
                                |view, _, window, cx| {
                                    if view.tool == Some(Tool::Objects) {
                                        view.deselect_object();
                                    }
                                    view.close_properties();
                                    view.workspace_focus.focus(window, cx);
                                    cx.notify();
                                },
                            )),
                        ),
                )
                .child(match tool {
                    Tool::Objects => scroll(self.object_details(window, cx)),
                    Tool::Assets => scroll(self.asset_properties(window, cx)),
                    Tool::Changes => scroll(self.change_properties(cx)),
                    Tool::Ui => scroll(self.screen_properties(window, cx)),
                    Tool::Project => scroll(self.project_settings(window, cx)),
                    Tool::Starter => scroll(self.starter_settings(window, cx)),
                    Tool::SceneDraft => scroll(self.scene_file_panel(window, cx)),
                    Tool::SettingsPage(page) => scroll(self.app_settings(page, window, cx)),
                    Tool::AgentEntry => scroll(self.agent_entry_properties(cx)),
                    Tool::Build
                    | Tool::Scenes
                    | Tool::Settings
                    | Tool::Warnings
                    | Tool::Agents
                    | Tool::AssetStudio => {
                        unreachable!("tool lists are only in navigation")
                    }
                })
                .when_some(self.deletion_footer(cx), |pane, footer| pane.child(footer))
            })
            .when(self.tool.is_some(), |panel| {
                panel.child(self.sidebar_grip(Sidebar::Properties, width, cx))
            });
        slide("tool-pane", width, self.tool.is_some(), content)
    }
}

impl Render for ReviewWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let play_panel_visible = self.play_panel_visible();
        let studio_visible = !play_panel_visible && self.asset_studio_visible();
        if self.panel_bounds.clear() {
            // Draw the viewport again around the pane's new width.
            window.request_animation_frame();
        }
        div()
            // The toolbar is always the first child.
            .on_children_prepainted(self.panel_bounds.child_recorder(EditorPanel::Toolbar, 0))
            .id("workspace")
            .track_focus(&self.workspace_focus)
            .tab_group()
            .on_key_down(cx.listener(Self::handle_key))
            .relative()
            .size_full()
            .when(self.resize_origin.is_some(), |app| app.cursor_col_resize())
            .bg(SHELL)
            .text_color(TEXT)
            .flex()
            .flex_col()
            .child(self.toolbar(cx))
            .when(self.loading, |app| {
                app.child(status_line("Loading project…", false))
            })
            .when_some(self.status.as_deref(), |app, status| {
                app.child(status_line(status, true))
            })
            // The top line reports work in progress and failures only. A clean
            // finish needs no banner; the Build pane keeps the last result.
            .when(
                !play_panel_visible
                    && !matches!(self.run_state, RunState::Finished(Ok(_)))
                    && (self.expanded_tool != Some(Tool::Build) || !self.menu_open),
                |app| {
                    app.when_some(self.run_state.message(), |app, status| {
                        app.child(status_line(
                            self.job_progress.as_deref().unwrap_or(status),
                            matches!(self.run_state, RunState::Finished(Err(_))),
                        ))
                    })
                },
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .on_children_prepainted({
                        let navigation =
                            self.panel_bounds.child_recorder(EditorPanel::Navigation, 0);
                        // The centre shows the Asset Studio or the workspace,
                        // whose scene records its own viewport bounds.
                        let scene = self.panel_bounds.child_recorder(
                            if studio_visible {
                                EditorPanel::AssetStudio
                            } else {
                                EditorPanel::Workspace
                            },
                            1,
                        );
                        move |children, window, cx| {
                            navigation(children.clone(), window, cx);
                            scene(children, window, cx);
                        }
                    })
                    .child(self.navigation(window, cx))
                    .when(self.projects.closed, |body| body.child(self.welcome(cx)))
                    .when(!self.projects.closed, |body| {
                        body.child(if play_panel_visible {
                            self.play_session_panel(cx)
                        } else if studio_visible {
                            self.asset_studio_panel(cx)
                        } else {
                            self.scene(window, cx)
                        })
                    })
                    // The scene places Properties under its own toolbar.
                    .when(
                        self.projects.closed || play_panel_visible || studio_visible,
                        |body| body.child(self.properties_overlay(window, cx)),
                    ),
            )
            .child(self.sidebar_drag_events(cx))
            .children(self.command_palette(window, cx))
            .children(self.setup_window(cx))
    }
}

fn status_line(text: &str, error: bool) -> Div {
    div()
        .px(SPACE_4)
        .py(SPACE_1)
        .text_size(TYPE_CONTROL)
        .truncate()
        .text_color(if error { ERROR } else { MUTED })
        .child(text.lines().next().unwrap_or(text).to_owned())
}

fn bar() -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(SPACE_2)
        .px(SPACE_3)
        .py(SPACE_2)
        .bg(TOOLBAR)
        .border_b_1()
        .border_color(BORDER)
}

pub(super) fn matches_entry(name: &str, id: &str, query: &str) -> bool {
    name.to_lowercase().contains(query) || id.to_lowercase().contains(query)
}

fn slide(id: &'static str, width: f32, open: bool, content: Div) -> AnyElement {
    div()
        .flex()
        .flex_none()
        .overflow_hidden()
        .child(content)
        .with_spring(
            id,
            SpringAnimation::new(SpringConfig::new(
                PANE_SPRING.0,
                PANE_SPRING.1,
                PANE_SPRING.2,
            ))
            .to(px(if open { 1. } else { 0. }))
            .with_epsilon(0.002),
            move |pane, progress| pane.w(px(width * progress.0.clamp(0., 1.))),
        )
        .into_any_element()
}

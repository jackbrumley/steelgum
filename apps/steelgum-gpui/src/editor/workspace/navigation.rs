use super::{ReviewWindow, Tool, app_settings::SettingsPage, matches_entry};
use crate::editor::{object_rename::object_label, recent::write_sidebar_width};
use crate::ui::tokens::{
    ACCENT, BORDER, MUTED, PANEL, SIDEBAR_GROUP_GAP, SIDEBAR_LIST_MIN_HEIGHT,
    SIDEBAR_LIST_RESERVED_HEIGHT, SPACE_2, SPACE_3,
};
use crate::ui::{
    search_field, sidebar_children, sidebar_group, sidebar_list, sidebar_note, sidebar_scroll_list,
    sidebar_section,
};
use gpui::{
    AnyElement, Context, DispatchPhase, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    Window, canvas, div, prelude::*, px,
};
use steelgum_platform::error_chain::ErrorChain;

const MIN_WIDTH: f32 = 152.;
const MAX_NAVIGATION_WIDTH: f32 = 540.;
const MIN_VIEWPORT: f32 = 160.;
const GRIP_WIDTH: f32 = 7.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::editor) enum Sidebar {
    Navigation,
    Properties,
}

impl Sidebar {
    fn other(self) -> Self {
        match self {
            Self::Navigation => Self::Properties,
            Self::Properties => Self::Navigation,
        }
    }

    fn direction(self) -> f32 {
        match self {
            Self::Navigation => 1.,
            Self::Properties => -1.,
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Navigation => "sidebar-width.json",
            Self::Properties => "properties-width.json",
        }
    }

    fn clamp_width(self, width: f32) -> f32 {
        match self {
            Self::Navigation => width.clamp(MIN_WIDTH, MAX_NAVIGATION_WIDTH),
            Self::Properties => width.max(MIN_WIDTH),
        }
    }
}

impl ReviewWindow {
    pub(super) fn navigation(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let section_height = (window.viewport_size().height - SIDEBAR_LIST_RESERVED_HEIGHT)
            .max(SIDEBAR_LIST_MIN_HEIGHT);
        let tools: Vec<_> = self.matching_tools().collect();
        if !self.menu_open {
            return div().into_any_element();
        }
        let width = self.sidebar_width(Sidebar::Navigation, window);
        div()
            .relative()
            .w(px(width))
            .h_full()
            .flex_none()
            .bg(PANEL)
            .border_r_1()
            .border_color(BORDER)
            .p(SPACE_3)
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .when(!self.projects.closed, |panel| {
                panel.child(
                    search_field(
                        &self.search,
                        &self.search_focus,
                        window,
                        self.menu_open,
                        cx.listener(|view, _, window, cx| {
                            view.search.clear();
                            view.focus_search(window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_click(cx.listener(|view, _, window, cx| view.focus_search(window, cx))),
                )
            })
            .child(
                sidebar_list()
                    .id("tool-results")
                    .gap(SIDEBAR_GROUP_GAP)
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .track_scroll(&self.navigation_scroll)
                    .when(tools.is_empty() && !self.projects.closed, |menu| {
                        menu.child(sidebar_note("No results"))
                    })
                    .children(tools.into_iter().enumerate().map(|(index, tool)| {
                        let count = match tool {
                            Tool::Changes => self
                                .changed_file_count()
                                .max(self.project.review.changes().len()),
                            Tool::Warnings => self.matching_warnings(String::new()).count(),
                            _ => 0,
                        };
                        let expanded = self.expanded_tool == Some(tool);
                        let button = sidebar_section(tool.label(), expanded)
                            .when(count > 0, |item| {
                                item.child(
                                    div().ml_auto().text_color(MUTED).child(count.to_string()),
                                )
                            })
                            .aria_description(tool.description())
                            .tab_stop(self.menu_open)
                            .on_hover(cx.listener(move |view, hovered, _, cx| {
                                let next = if *hovered {
                                    Some(tool)
                                } else if view.hovered_tool == Some(tool) {
                                    None
                                } else {
                                    return;
                                };
                                if view.hovered_tool != next {
                                    view.hovered_tool = next;
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if view.menu_open {
                                    view.activate_tool(tool, cx);
                                }
                            }));
                        sidebar_group(tool == Tool::Settings && index > 0)
                            .child(button)
                            .when(expanded, |row| {
                                let children = match tool {
                                    Tool::Scenes => self.scenes_navigation(section_height, cx),
                                    Tool::Ui => self.screen_navigation(section_height, cx),
                                    Tool::Objects => self.scene_objects(section_height, cx),
                                    Tool::Warnings => self.warnings_navigation(section_height, cx),
                                    Tool::Assets => self.assets_navigation(section_height, cx),
                                    Tool::AssetStudio => {
                                        self.asset_studio_navigation(section_height, cx)
                                    }
                                    Tool::Settings => self.settings_navigation(section_height, cx),
                                    Tool::Project
                                    | Tool::Starter
                                    | Tool::SceneDraft
                                    | Tool::AgentEntry
                                    | Tool::SettingsPage(_) => {
                                        unreachable!("project panes are not navigation tools")
                                    }
                                    Tool::Changes | Tool::Build | Tool::Agents => {
                                        let body = match tool {
                                            Tool::Changes => self.changes_navigation(cx),
                                            Tool::Build => self.build(cx),
                                            Tool::Agents => self.agents_navigation(cx),
                                            _ => unreachable!(),
                                        };
                                        sidebar_scroll_list("section-items", section_height)
                                            .child(body)
                                            .into_any_element()
                                    }
                                };
                                row.child(sidebar_children().child(children))
                            })
                    })),
            )
            .child(self.sidebar_grip(Sidebar::Navigation, width, cx))
            .into_any_element()
    }

    fn stored_width(&self, side: Sidebar) -> f32 {
        match side {
            Sidebar::Navigation => self.navigation_width,
            Sidebar::Properties => self.properties_width,
        }
    }

    fn available_sidebar_width(&self, window: &Window) -> f32 {
        (window.viewport_size().width.0 - MIN_VIEWPORT).max(MIN_WIDTH)
    }

    pub(super) fn sidebar_width(&self, side: Sidebar, window: &Window) -> f32 {
        let available = self.available_sidebar_width(window);
        let width = side.clamp_width(self.stored_width(side));
        if !self.menu_open || self.tool.is_none() {
            return width.min(available);
        }
        let other = side.other().clamp_width(self.stored_width(side.other()));
        let total = width + other;
        if total <= available {
            return width;
        }
        let extra = (available - 2. * MIN_WIDTH).max(0.);
        MIN_WIDTH + (width - MIN_WIDTH) * extra / (total - 2. * MIN_WIDTH).max(1.)
    }

    fn resize_sidebar(&mut self, side: Sidebar, width: f32, window: &Window) {
        let mut available = self.available_sidebar_width(window);
        if self.menu_open && self.tool.is_some() {
            available -= self.sidebar_width(side.other(), window);
        }
        let width = width.clamp(MIN_WIDTH, side.clamp_width(available));
        match side {
            Sidebar::Navigation => self.navigation_width = width,
            Sidebar::Properties => self.properties_width = width,
        }
    }

    pub(super) fn sidebar_grip(
        &self,
        side: Sidebar,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (id, label) = match side {
            Sidebar::Navigation => ("navigation-resize", "Resize tool sidebar"),
            Sidebar::Properties => ("properties-resize", "Resize properties sidebar"),
        };
        div()
            .id(id)
            .absolute()
            .top_0()
            .bottom_0()
            .when(side == Sidebar::Navigation, |grip| grip.right_0())
            .when(side == Sidebar::Properties, |grip| grip.left_0())
            .w(px(GRIP_WIDTH))
            .cursor_col_resize()
            .hover(|grip| grip.bg(ACCENT))
            .tab_index(0)
            .role(gpui::accesskit::Role::Splitter)
            .aria_label(label)
            .aria_value(format!("{} pixels", width.round()))
            .block_mouse_except_scroll()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                    view.resize_origin = Some((side, event.position.x, width));
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_key_down(
                cx.listener(move |view, event: &gpui::KeyDownEvent, window, cx| {
                    let offset = match event.keystroke.key.as_str() {
                        "left" => -16.,
                        "right" => 16.,
                        _ => return,
                    };
                    view.resize_sidebar(side, width + side.direction() * offset, window);
                    view.persist_sidebar_width(side, cx);
                    cx.stop_propagation();
                }),
            )
    }

    pub(super) fn sidebar_drag_events(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // A narrow grip moves during the gesture, so capture move and release on the window.
        let entity = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let moving = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = moving.update(cx, |view, cx| {
                        let Some((side, start, width)) = view.resize_origin else {
                            return;
                        };
                        if event.pressed_button == Some(MouseButton::Left) {
                            view.resize_sidebar(
                                side,
                                width + side.direction() * (event.position.x - start).0,
                                window,
                            );
                            cx.notify();
                            cx.stop_propagation();
                        } else {
                            view.finish_sidebar_resize(cx);
                        }
                    });
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let _ = entity.update(cx, |view, cx| {
                        if view.resize_origin.is_some() {
                            view.finish_sidebar_resize(cx);
                            cx.stop_propagation();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0()
    }

    fn finish_sidebar_resize(&mut self, cx: &mut Context<Self>) {
        if let Some((side, _, width)) = self.resize_origin.take() {
            if width != self.stored_width(side) {
                self.persist_sidebar_width(side, cx);
            } else {
                cx.notify();
            }
        }
    }

    fn persist_sidebar_width(&mut self, side: Sidebar, cx: &mut Context<Self>) {
        if let Err(error) = write_sidebar_width(side.file(), self.stored_width(side)) {
            self.status = Some(format!(
                "Could not save the sidebar width: {}",
                ErrorChain(error.as_ref())
            ));
        }
        cx.notify();
    }

    pub(in crate::editor) fn child_query(&self, tool: Tool) -> String {
        let query = self.search.trim().to_lowercase();
        if tool.label().to_lowercase().contains(&query) {
            String::new()
        } else {
            query
        }
    }

    pub(super) fn has_nested_match(&self, tool: Tool, query: &str) -> bool {
        self.first_nested_match(tool, query).is_some()
    }

    fn first_nested_match(&self, tool: Tool, query: &str) -> Option<SidebarResult> {
        match tool {
            Tool::Scenes => self.matching_scene(query).map(SidebarResult::Scene),
            Tool::Objects => self
                .scene_revision()
                .objects()
                .iter()
                .find(|object| matches_entry(&object_label(object), &object.id, query))
                .map(|object| SidebarResult::Object(object.id.clone())),
            Tool::Warnings => self
                .matching_warnings(query.to_owned())
                .next()
                .map(|_| SidebarResult::Warnings),
            Tool::Changes => self
                .project
                .review
                .changes()
                .iter()
                .find(|change| matches_entry(&self.object_title(&change.id), &change.id, query))
                .map(|change| SidebarResult::Object(change.id.clone()))
                .or_else(|| {
                    self.matching_changed_file(query)
                        .map(SidebarResult::ChangedFile)
                }),
            Tool::Assets => self
                .asset_paths()
                .iter()
                .find(|path| matches_entry(&path.to_string_lossy(), "", query))
                .cloned()
                .map(SidebarResult::Asset),
            Tool::Ui => self
                .screen_choices()
                .find(|(id, title)| matches_entry(title, id, query))
                .map(|(id, _)| SidebarResult::Screen(id.to_owned())),
            Tool::Settings => SettingsPage::matching(query)
                .next()
                .map(SidebarResult::Settings),
            // The Asset Studio filters its model list by the same search, so
            // a matching model keeps the tool in the menu.
            Tool::AssetStudio => self
                .studio
                .catalog()?
                .browse(self.studio.filter, query)
                .next()
                .map(|model| SidebarResult::StudioModel(model.path.clone())),
            Tool::Build
            | Tool::Agents
            | Tool::AgentEntry
            | Tool::Project
            | Tool::Starter
            | Tool::SceneDraft
            | Tool::SettingsPage(_) => None,
        }
    }

    pub(super) fn activate_search_result(&mut self, tool: Tool, cx: &mut Context<Self>) {
        let query = self.child_query(tool);
        match (!query.is_empty())
            .then(|| self.first_nested_match(tool, &query))
            .flatten()
        {
            Some(SidebarResult::Scene(path)) => self.open_scene_from_browser(path, cx),
            Some(SidebarResult::Object(id)) => {
                self.show_tool(tool);
                self.select_object(id, cx);
            }
            Some(SidebarResult::Warnings) => self.open_navigation_tool(Tool::Warnings, cx),
            Some(SidebarResult::ChangedFile(path)) => self.select_changed_file(path, cx),
            Some(SidebarResult::Screen(id)) => {
                self.select_screen(id);
                cx.notify();
            }
            Some(SidebarResult::Asset(path)) => {
                self.show_tool(tool);
                self.preview_asset(path, cx);
            }
            Some(SidebarResult::Settings(page)) => self.open_app_settings(page, cx),
            Some(SidebarResult::StudioModel(path)) => {
                self.open_asset_studio(cx);
                if let Err(error) = self.studio_select_asset(&path, cx) {
                    self.status = Some(format!("{error:#}"));
                }
            }
            None => self.open_navigation_tool(tool, cx),
        }
    }
}

enum SidebarResult {
    Scene(std::path::PathBuf),
    Object(String),
    Warnings,
    Screen(String),
    Asset(std::path::PathBuf),
    ChangedFile(std::path::PathBuf),
    Settings(SettingsPage),
    StudioModel(std::path::PathBuf),
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::Arc;

    use gpui::{AppContext, HeadlessAppContext};
    use gpui_wgpu::CosmicTextSystem;

    use super::*;
    use crate::editor::Project;

    #[test]
    fn search_matches_nested_objects_and_their_changes() {
        let project = Project::demo(crate::demo().unwrap());
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let view = app.new(|cx| ReviewWindow::new(project, cx));
        app.update(|cx| {
            view.update(cx, |view, cx| {
                view.search = " plate ".into();
                let results = view.matching_tools().collect::<Vec<_>>();
                assert!(results == [Tool::Objects, Tool::Changes]);
                assert!(view.tool.is_none());
                view.activate_search_result(Tool::Objects, cx);
                assert!(view.tool == Some(Tool::Objects));
                assert_eq!(view.selected.as_deref(), Some("plate"));
            });
        });
    }

    #[test]
    fn settings_and_project_tools_share_one_expanded_section() {
        let project = Project::demo(crate::demo().unwrap());
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let view = app.new(|cx| ReviewWindow::new(project, cx));
        app.update(|cx| {
            view.update(cx, |view, cx| {
                view.activate_tool(Tool::Ui, cx);
                assert!(view.expanded_tool == Some(Tool::Ui));

                view.search = "viewport".into();
                assert!(view.matching_tools().eq([Tool::Settings]));
                view.activate_search_result(Tool::Settings, cx);
                assert!(view.expanded_tool == Some(Tool::Settings));
                assert!(view.tool == Some(Tool::SettingsPage(SettingsPage::Viewport)));

                view.search.clear();
                view.activate_tool(Tool::Ui, cx);
                assert!(view.expanded_tool == Some(Tool::Ui));
                assert!(view.tool.is_none());

                view.open_app_settings(SettingsPage::Viewport, cx);
                assert!(view.expanded_tool == Some(Tool::Settings));
                view.activate_tool(Tool::Settings, cx);
                assert!(view.expanded_tool.is_none());
                assert!(view.tool.is_none());
            });
        });
    }
}

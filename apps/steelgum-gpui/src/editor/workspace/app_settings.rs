use std::{cell::Cell, rc::Rc};

use gpui::{AnyElement, Context, Div, Pixels, canvas, deferred, div, prelude::*};

use super::{ReviewWindow, Tool, matches_entry};
use crate::settings::{
    InspectionZoom, LookDirection, LookSensitivity, MovementSpeed, PreviewRenderer, RenderScale,
    Settings, Shadows, ViewportSettings,
};
use crate::ui::tokens::{
    ACCENT, BORDER, PANEL, RADIUS_CONTROL, SELECTED, SPACE_1, SPACE_2, SPACE_3, TEXT,
};
use crate::ui::{Icon, action, note, sidebar_action, sidebar_item, sidebar_scroll_list};

#[derive(Clone, Copy, PartialEq)]
pub(in crate::editor) enum SettingsPage {
    General,
    Agents,
    Updates,
    Viewport,
    Environment,
    Game,
    Debug,
}

impl SettingsPage {
    const ALL: [Self; 7] = [
        Self::General,
        Self::Agents,
        Self::Updates,
        Self::Viewport,
        Self::Environment,
        Self::Game,
        Self::Debug,
    ];

    pub(super) fn matching(query: &str) -> impl Iterator<Item = Self> + '_ {
        Self::ALL
            .into_iter()
            .filter(move |page| matches_entry(page.label(), "", query))
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Agents => "Agent Access",
            Self::Updates => "Updates",
            Self::Viewport => "Viewport",
            Self::Environment => "Environment",
            Self::Game => "Game Settings",
            Self::Debug => "Debug",
        }
    }
}

const RENDERERS: &[(&str, PreviewRenderer)] = &[
    ("renderer-bevy", PreviewRenderer::Bevy),
    ("renderer-software", PreviewRenderer::Software),
    #[cfg(target_os = "linux")]
    ("renderer-godot", PreviewRenderer::Godot),
];

impl ReviewWindow {
    pub(super) fn settings_navigation(&self, height: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let query = self.child_query(Tool::Settings);
        sidebar_scroll_list("settings-list", height)
            .children(SettingsPage::matching(&query).map(|page| {
                sidebar_item(
                    gpui::SharedString::from(format!("settings-page-{}", page.label())),
                    page.label(),
                    self.tool == Some(Tool::SettingsPage(page)),
                )
                .on_click(cx.listener(move |view, _, _, cx| view.open_app_settings(page, cx)))
            }))
            .into_any_element()
    }

    pub(super) fn open_app_settings(&mut self, page: SettingsPage, cx: &mut Context<Self>) {
        if !SettingsPage::matching(&self.child_query(Tool::Settings)).any(|item| item == page) {
            self.search.clear();
        }
        self.project_controls.renderer_menu_index = None;
        self.menu_open = true;
        self.navigation_scroll.scroll_to_bottom();
        self.show_tool(Tool::SettingsPage(page));
        cx.notify();
    }

    pub(super) fn app_settings(
        &self,
        page: SettingsPage,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match page {
            SettingsPage::General => {
                let path = match Settings::path() {
                    Ok(path) => path.display().to_string(),
                    Err(error) => format!("{error:#}"),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_2)
                    .child(note("Settings apply to Steelgum on this computer."))
                    .child(note("Settings file"))
                    .child(div().overflow_hidden().child(path))
            }
            SettingsPage::Agents => self.agent_settings(cx),
            SettingsPage::Updates => crate::updates::settings_panel(cx),
            SettingsPage::Viewport => self.viewport_settings(cx),
            SettingsPage::Environment => self.environment_panel(window, cx),
            SettingsPage::Game => self.game_settings_panel(window, cx),
            SettingsPage::Debug => self.debug_settings(cx),
        };
        body.into_any_element()
    }

    fn viewport_settings(&self, cx: &mut Context<Self>) -> Div {
        let current = self.settings.viewport;
        let rendering = self
            .project
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.rendering.as_deref());
        let shaded = if rendering.is_some() {
            "Game"
        } else {
            "Shaded"
        };
        let can_show_shadows = !current.quality.flat_lighting
            && rendering.is_none_or(|rendering| rendering.environment.sun_shadows);
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(SPACE_3)
            .child(note("Applies to the editor viewport across projects. Play uses the project's game runner."))
            .child(self.preview_renderer_menu(cx))
            .child(choices(
                "Movement Speed (units/sec)",
                current.movement_speed,
                [
                    ("movement-speed-slow", "12", MovementSpeed::Slow),
                    ("movement-speed-normal", "18", MovementSpeed::Normal),
                    ("movement-speed-fast", "24", MovementSpeed::Fast),
                    ("movement-speed-very-fast", "36", MovementSpeed::VeryFast),
                ],
                cx,
                |settings, speed| settings.movement_speed = speed,
            ))
            .child(choices(
                "Camera Collision",
                current.camera_collision,
                [
                    ("camera-collision-off", "Off", false),
                    ("camera-collision-on", "On", true),
                ],
                cx,
                |settings, collision| settings.camera_collision = collision,
            ))
            .child(choices(
                "Right-click Zoom",
                current.inspection_zoom,
                [
                    ("inspection-zoom-two", "2×", InspectionZoom::Two),
                    ("inspection-zoom-four", "4×", InspectionZoom::Four),
                    ("inspection-zoom-six", "6×", InspectionZoom::Six),
                    ("inspection-zoom-eight", "8×", InspectionZoom::Eight),
                ],
                cx,
                |settings, zoom| settings.inspection_zoom = zoom,
            ))
            .child(choices(
                "Look Sensitivity",
                current.look.sensitivity,
                [
                    ("look-sensitivity-half", "50%", LookSensitivity::Half),
                    (
                        "look-sensitivity-three-quarters",
                        "75%",
                        LookSensitivity::ThreeQuarters,
                    ),
                    ("look-sensitivity-full", "100%", LookSensitivity::Full),
                    (
                        "look-sensitivity-high",
                        "125%",
                        LookSensitivity::OneAndQuarter,
                    ),
                ],
                cx,
                |settings, sensitivity| settings.look.sensitivity = sensitivity,
            ))
            .child(choices(
                "Look Drag Direction",
                current.look.direction,
                [
                    ("look-grab-scene", "Grab Scene", LookDirection::GrabScene),
                    ("look-mouse-look", "Mouse Look", LookDirection::MouseLook),
                ],
                cx,
                |settings, direction| settings.look.direction = direction,
            ))
            .child(choices(
                "Lighting",
                current.quality.flat_lighting,
                [
                    ("lighting-scene", shaded, false),
                    ("lighting-flat", "Flat", true),
                ],
                cx,
                |settings, flat| settings.quality.flat_lighting = flat,
            ))
            .child(choices(
                "Editor Overlays",
                current.quality.hide_editor_overlays,
                [("overlays-on", "On", false), ("overlays-off", "Off", true)],
                cx,
                |settings, hidden| settings.quality.hide_editor_overlays = hidden,
            ))
            .when(!current.quality.hide_editor_overlays, |panel| {
                panel.child(choices(
                    "Floor Grid",
                    current.quality.show_grid,
                    [("grid-off", "Off", false), ("grid-ten", "10 units", true)],
                    cx,
                    |settings, grid| settings.quality.show_grid = grid,
                ))
            })
            .when(can_show_shadows, |panel| {
                panel.child(choices(
                    "Shadows",
                    current.quality.shadows,
                    [
                        ("shadows-off", "Off", Shadows::Off),
                        ("shadows-low", "Low", Shadows::Low),
                        ("shadows-high", "High", Shadows::High),
                    ],
                    cx,
                    |settings, shadows| settings.quality.shadows = shadows,
                ))
            })
            .child(choices(
                "Render Scale",
                current.quality.render_scale,
                [
                    ("scale-full", "100%", RenderScale::Full),
                    ("scale-three-quarters", "75%", RenderScale::ThreeQuarters),
                    ("scale-half", "50%", RenderScale::Half),
                ],
                cx,
                |settings, render_scale| settings.quality.render_scale = render_scale,
            ))
            .child(choices(
                "Show FPS",
                current.show_fps,
                [("fps-on", "On", true), ("fps-off", "Off", false)],
                cx,
                |settings, show_fps| settings.show_fps = show_fps,
            ))
            .when(current != ViewportSettings::default(), |panel| {
                panel.child(
                    action("reset-viewport-settings", "Reset to Defaults", false).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.save_viewport_settings(ViewportSettings::default(), cx)
                        }),
                    ),
                )
            })
    }

    fn debug_settings(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap(SPACE_2)
            .child(
                action("open-update-log", "Open Update Log", false).on_click(cx.listener(
                    |view, _, _, cx| {
                        if let Err(error) = steelgum_update::open_update_log() {
                            view.status = Some(format!("Could not open the update log: {error}"));
                            cx.notify();
                        }
                    },
                )),
            )
            .child(
                action("renderer-godot-window", "Open separate Godot window", false)
                    .on_click(cx.listener(|view, _, _, cx| view.open_godot_preview(cx))),
            )
            .child(
                action("renderer-export-o3de", "Export scene as GLB…", false)
                    .on_click(cx.listener(|view, _, _, cx| view.export_atom_preview(cx))),
            )
    }

    fn preview_renderer_menu(&self, cx: &mut Context<Self>) -> Div {
        let current = self.settings.viewport.renderer;
        let active = self.project_controls.renderer_menu_index;
        let current_index = RENDERERS
            .iter()
            .position(|(_, renderer)| *renderer == current)
            .unwrap_or_default();
        let bounds = Rc::new(Cell::<Option<gpui::Bounds<Pixels>>>::new(None));
        let record = Rc::clone(&bounds);
        let trigger = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(SPACE_2)
            .w_full()
            .child(div().truncate().child(current.label()))
            .child(Icon::ChevronDown.element(TEXT));

        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(SPACE_1)
            .child(note("Preview renderer"))
            .child(
                div()
                    .relative()
                    .w_full()
                    .child(
                        action("choose-preview-renderer", trigger, active.is_some())
                            .w_full()
                            .aria_label(format!("Preview renderer: {}", current.label()))
                            .aria_expanded(active.is_some())
                            .on_click(cx.listener(move |view, _, _, cx| {
                                let index = &mut view.project_controls.renderer_menu_index;
                                *index = if index.is_some() {
                                    None
                                } else {
                                    Some(current_index)
                                };
                                cx.notify();
                            }))
                            .on_key_down(cx.listener(
                                move |view, event: &gpui::KeyDownEvent, _, cx| {
                                    let index = &mut view.project_controls.renderer_menu_index;
                                    match event.keystroke.key.as_str() {
                                        "down" => {
                                            *index = Some(index.map_or(current_index, |i| {
                                                (i + 1) % RENDERERS.len()
                                            }))
                                        }
                                        "up" => {
                                            *index = Some(index.map_or(current_index, |i| {
                                                (i + RENDERERS.len() - 1) % RENDERERS.len()
                                            }))
                                        }
                                        "escape" if index.is_some() => *index = None,
                                        "enter" if index.is_some() => {
                                            let renderer =
                                                RENDERERS[index.take().unwrap_or_default()].1;
                                            view.select_preview_renderer(renderer, cx);
                                        }
                                        _ => return,
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                },
                            )),
                    )
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), _, _| record.set(Some(bounds)),
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when_some(active, |anchor, active| {
                        anchor.child(
                            deferred(self.renderer_options(active, bounds, cx)).with_priority(1),
                        )
                    }),
            )
            .when(current == PreviewRenderer::Software, |menu| {
                menu.child(note(
                    "Interactive box and lighting preview. Use Bevy for transforms and capture.",
                ))
            })
    }

    fn renderer_options(
        &self,
        active: usize,
        trigger: Rc<Cell<Option<gpui::Bounds<Pixels>>>>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let current = self.settings.viewport.renderer;
        div()
            .id("preview-renderer-options")
            .role(gpui::accesskit::Role::Menu)
            .absolute()
            .top_full()
            .left_0()
            .right_0()
            .mt(SPACE_1)
            .occlude()
            .bg(PANEL)
            .border_1()
            .border_color(BORDER)
            .rounded(RADIUS_CONTROL)
            .flex()
            .flex_col()
            .p(SPACE_1)
            .on_mouse_down_out(
                cx.listener(move |view, event: &gpui::MouseDownEvent, _, cx| {
                    if trigger
                        .get()
                        .is_none_or(|bounds| !bounds.contains(&event.position))
                    {
                        view.project_controls.renderer_menu_index = None;
                        cx.notify();
                    }
                }),
            )
            .children(
                RENDERERS
                    .iter()
                    .enumerate()
                    .map(|(index, &(id, renderer))| {
                        let selected = current == renderer;
                        let row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(SPACE_2)
                            .w_full()
                            .child(renderer.label())
                            .when(selected, |row| row.child(Icon::Check.element(ACCENT)));
                        sidebar_action(id, row, selected)
                            .role(gpui::accesskit::Role::MenuItem)
                            .tab_stop(false)
                            .when(index == active, |row| row.bg(SELECTED))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.select_preview_renderer(renderer, cx);
                            }))
                    }),
            )
    }

    fn select_preview_renderer(&mut self, renderer: PreviewRenderer, cx: &mut Context<Self>) {
        self.project_controls.renderer_menu_index = None;
        let mut next = self.settings.viewport;
        next.renderer = renderer;
        self.save_viewport_settings(next, cx);
        cx.notify();
    }

    fn save_viewport_settings(&mut self, viewport: ViewportSettings, cx: &mut Context<Self>) {
        if self.settings.viewport == viewport {
            return;
        }
        let next = Settings {
            viewport,
            ..self.settings
        };
        match Settings::path().and_then(|path| next.save(&path)) {
            Ok(()) => {
                self.settings = next;
            }
            Err(error) => self.status = Some(format!("{error:#}")),
        }
        cx.notify();
    }
}

fn choices<T: Copy + PartialEq + 'static, const N: usize>(
    label: &'static str,
    current: T,
    options: [(&'static str, &'static str, T); N],
    cx: &mut Context<ReviewWindow>,
    edit: impl Fn(&mut ViewportSettings, T) + Copy + 'static,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(SPACE_1)
        .child(note(label))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(SPACE_1)
                .children(options.map(|(id, title, value)| {
                    let selected = value == current;
                    action(id, title, selected)
                        .aria_label(format!("{label}: {title}"))
                        .aria_toggled(if selected {
                            gpui::accesskit::Toggled::True
                        } else {
                            gpui::accesskit::Toggled::False
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            let mut next = view.settings.viewport;
                            edit(&mut next, value);
                            view.save_viewport_settings(next, cx)
                        }))
                })),
        )
}

mod agents;
#[cfg(test)]
mod tests;

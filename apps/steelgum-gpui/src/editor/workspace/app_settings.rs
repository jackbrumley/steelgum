use gpui::{AnyElement, Context, Div, Pixels, div, prelude::*};

use super::{ReviewWindow, Tool, matches_entry};
use crate::settings::{
    InspectionZoom, LookDirection, LookSensitivity, MovementSpeed, RenderScale, Settings, Shadows,
    ViewportSettings,
};
use crate::ui::tokens::{SPACE_1, SPACE_2, SPACE_3};
use crate::ui::{action, note, sidebar_item, sidebar_scroll_list};
use steelgum_platform::error_chain::ErrorChain;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::editor) enum SettingsPage {
    General,
    Setup,
    Agents,
    Updates,
    Viewport,
    Environment,
    Game,
    Debug,
}

impl SettingsPage {
    const ALL: [Self; 8] = [
        Self::General,
        Self::Setup,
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
            Self::Setup => "Setup",
            Self::Agents => "Agent Access",
            Self::Updates => "Updates",
            Self::Viewport => "Viewport",
            Self::Environment => "Environment",
            Self::Game => "Game Settings",
            Self::Debug => "Debug",
        }
    }
}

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

    pub(in crate::editor) fn open_app_settings(
        &mut self,
        page: SettingsPage,
        cx: &mut Context<Self>,
    ) {
        if !SettingsPage::matching(&self.child_query(Tool::Settings)).any(|item| item == page) {
            self.search.clear();
        }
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
                    Err(error) => ErrorChain(error.as_ref()).to_string(),
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(SPACE_2)
                    .child(note("Settings apply to Steelgum on this computer."))
                    .child(note("Settings file"))
                    .child(div().overflow_hidden().child(path))
            }
            SettingsPage::Setup => self.setup_page(cx),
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
                            view.status = Some(format!(
                                "Could not open the update log: {}",
                                ErrorChain(&error)
                            ));
                            cx.notify();
                        }
                    },
                )),
            )
            .child(
                action("renderer-export-o3de", "Export scene as GLB…", false)
                    .on_click(cx.listener(|view, _, _, cx| view.export_atom_preview(cx))),
            )
    }

    fn save_viewport_settings(&mut self, viewport: ViewportSettings, cx: &mut Context<Self>) {
        if self.settings.viewport == viewport {
            return;
        }
        let next = Settings {
            viewport,
            ..self.settings.clone()
        };
        match Settings::path().and_then(|path| next.save(&path)) {
            Ok(()) => {
                self.settings = next;
            }
            Err(error) => self.status = Some(ErrorChain(error.as_ref()).to_string()),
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

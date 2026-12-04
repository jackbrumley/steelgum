use gpui::{Context, Div, Window, div, prelude::*, px};

use super::app_settings::SettingsPage;
use super::{ReviewWindow, Tool, bar};
use crate::live_bridge::EditorPanel;
use crate::ui::tokens::{
    BORDER, CONTROL_HEIGHT, ERROR, MUTED, RADIUS_CONTROL, SHELL, SPACE_1, SPACE_2, SPACE_4,
    TYPE_CAPTION, TYPE_CONTROL, WEIGHT_HEADING,
};
use crate::ui::{action, note};
use crate::viewport::{EditMode, ViewportEvent};

impl ReviewWindow {
    pub(in crate::editor) fn viewport_edit_mode(&self) -> Option<EditMode> {
        (self.tool == Some(Tool::Objects)
            && !self.before
            && self.project.source.is_some()
            && !self.settings.viewport.quality.hide_editor_overlays)
            .then_some(self.definitions.edit_mode)
            .flatten()
    }

    pub(in crate::editor) fn snap_transform(&self) -> bool {
        self.definitions.snap
    }

    fn viewport_event(&mut self, event: ViewportEvent, cx: &mut Context<Self>) {
        if self.play_panel_visible() {
            return;
        }
        match event {
            ViewportEvent::Select { id, extend } => self.select_from_viewport(id, extend, cx),
            ViewportEvent::Transform(frame, commit) => {
                if self.tool != Some(Tool::Objects)
                    || !frame.same_transform_context(&self.viewport_view())
                {
                    return;
                }
                let Some(id) = frame.selection.as_ref() else {
                    return;
                };
                let Some(object) = frame.scene().object(id) else {
                    return;
                };
                let mut properties = steelgum::scene_edit::ObjectProperties::from(object);
                properties.center = commit.transform.center;
                properties.size = commit.transform.size;
                self.submit_scene_edit(
                    steelgum::scene_edit::SceneEdit::Properties {
                        id: id.clone(),
                        properties: Box::new(properties),
                    },
                    frame.review.working_text().map(str::to_owned),
                    Some(commit),
                    cx,
                );
            }
        }
    }

    fn go_to_scene_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.apply_scene_start_camera() {
            self.viewport_focus.focus(window, cx);
        }
        cx.notify();
    }

    /// Whether the shown scene's rendering profile sets an editor camera start.
    pub(in crate::editor) fn has_scene_start(&self) -> bool {
        self.viewport_view()
            .scene_rendering()
            .is_some_and(|profile| profile.editor_camera_start.is_some())
    }

    pub(in crate::editor) fn apply_scene_start_camera(&mut self) -> bool {
        let view = self.viewport_view();
        let Some(start) = view
            .scene_rendering()
            .and_then(|profile| profile.editor_camera_start.as_ref())
        else {
            return false;
        };
        let Some(position) = start.position(view.scene()) else {
            self.status.get_or_insert_with(|| {
                format!(
                    "Scene start anchor ‘{}’ is missing from this revision.",
                    start.anchor
                )
            });
            return false;
        };
        self.focus = false;
        self.top_down = false;
        self.viewport
            .go_to_scene_start(position, start.yaw_degrees, start.pitch_degrees);
        true
    }

    pub(super) fn scene(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let screen = self.screen_preview();
        let previewing_screen = screen.is_some();
        let hint = self
            .hovered_tool
            .filter(|tool| {
                self.menu_open
                    && !window.last_input_was_keyboard()
                    && self.matching_tools().any(|visible| visible == *tool)
            })
            .map(Tool::description)
            .or_else(|| self.build_profile_hint(window))
            .or_else(|| previewing_screen.then_some("UI preview"))
            .or_else(|| match (self.viewport_edit_mode(), self.top_down) {
                (Some(EditMode::Move), true) => Some("Hover an edge and drag to move"),
                (Some(EditMode::Move), false) => Some("Hover a face and drag to move"),
                (Some(EditMode::Resize), true) => {
                    Some("Drag an edge to stretch or a corner to scale")
                }
                (Some(EditMode::Resize), false) => {
                    Some("Drag a face to stretch or a corner to scale")
                }
                (None, _) => None,
            })
            .or_else(|| {
                (self.selected.is_some()
                    && matches!(self.tool, Some(Tool::Objects | Tool::Changes)))
                .then_some({
                    if self.top_down {
                        "Click to select · WASD or middle-drag to pan · Shift to move faster"
                    } else {
                        "Click to select · Drag to look · Alt-drag to orbit · Hold right-click to zoom"
                    }
                })
            })
            .or(Some(if self.top_down {
                "WASD to pan · Scroll to zoom · Shift to move faster"
            } else {
                "Drag to look · Hold right-click to zoom · WASD to move · Space/Ctrl up/down"
            }));
        let view = self.viewport_view();
        let has_scene_start = self.has_scene_start();
        let source = self.project.source.as_ref();
        let title = source.and_then(|(_, path)| path.file_stem()).map_or_else(
            || "Door Room".into(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let selection_missing = self.focus
            && self.selected.as_deref().is_some_and(|id| {
                view.scene().object(id).is_none() && view.scene().group(id).is_none()
            });
        let surface = if selection_missing {
            div()
                .id("missing-selection")
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(note("The selected object is missing from this revision."))
                .on_click(cx.listener(|view, _, _, cx| view.select_from_viewport(None, false, cx)))
                .into_any_element()
        } else {
            let entity = cx.weak_entity();
            let app = cx.to_async();
            self.viewport.element(
                view,
                &self.viewport_focus,
                self.settings.viewport,
                move |event| {
                    let entity = entity.clone();
                    app.spawn(async move |cx| {
                        let _ = entity.update(cx, |view, cx| view.viewport_event(event, cx));
                    })
                    .detach();
                },
            )
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .on_children_prepainted(self.panel_bounds.child_recorder(EditorPanel::Scene, 1))
            .child(
                bar()
                    .flex_wrap()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(56.))
                            .truncate()
                            .font_weight(WEIGHT_HEADING)
                            .child(title),
                    )
                    .when(
                        self.tool == Some(Tool::Objects)
                            && self.selected.is_some()
                            && !self.before
                            && !self.settings.viewport.quality.hide_editor_overlays
                            && source.is_some(),
                        |bar| {
                            bar.children(
                                [("Move", EditMode::Move), ("Resize", EditMode::Resize)].map(
                                    |(label, mode)| {
                                        action(
                                            label,
                                            label,
                                            self.definitions.edit_mode == Some(mode),
                                        )
                                        .on_click(
                                            cx.listener(move |view, _, _, cx| {
                                                view.definitions.edit_mode =
                                                    (view.definitions.edit_mode != Some(mode))
                                                        .then_some(mode);
                                                cx.notify();
                                            }),
                                        )
                                    },
                                ),
                            )
                            .child(
                                action("snap-transform", "Snap", self.definitions.snap)
                                    .tooltip(crate::ui::text_tooltip(
                                        "Snap movement and size changes to 0.25 world units",
                                    ))
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.definitions.snap = !view.definitions.snap;
                                        cx.notify();
                                    })),
                            )
                        },
                    )
                    .child(note(if self.before { "Before" } else { "After" }).flex_none())
                    .children(
                        [
                            ("3D", false, "viewport.view_3d"),
                            ("2D", true, "viewport.view_2d"),
                        ]
                        .map(|(title, top_down, command)| {
                            action(title, title, top_down == self.top_down).on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.invoke_command(command, window, cx);
                                },
                            ))
                        }),
                    )
                    .when(!previewing_screen, |bar| {
                        bar.child(action("frame-scene", "Frame Scene", false).on_click(
                            cx.listener(|view, _, window, cx| {
                                view.invoke_command("viewport.frame_scene", window, cx);
                            }),
                        ))
                    })
                    .when(!previewing_screen && has_scene_start, |bar| {
                        bar.child(
                            action("go-to-scene-start", "Go to Scene Start", false).on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.go_to_scene_start(window, cx);
                                }),
                            ),
                        )
                    })
                    .when(
                        !previewing_screen && self.project.review.working_text().is_some(),
                        |bar| {
                            bar.child(
                                action(
                                    "scene-environment",
                                    "Environment",
                                    self.tool
                                        == Some(Tool::SettingsPage(SettingsPage::Environment)),
                                )
                                .on_click(cx.listener(
                                    |view, _, _, cx| {
                                        view.open_app_settings(SettingsPage::Environment, cx)
                                    },
                                )),
                            )
                        },
                    )
                    .when(self.settings.viewport.show_fps, |bar| {
                        bar.child(
                            div()
                                .w(px(63.))
                                .flex_none()
                                .text_right()
                                .text_size(TYPE_CAPTION)
                                .text_color(MUTED)
                                .child(if self.viewport_fps == 0 {
                                    "FPS idle".to_owned()
                                } else {
                                    format!("{} FPS", self.viewport_fps)
                                }),
                        )
                    })
                    .child(
                        action(
                            "preview-settings",
                            "Preview Settings",
                            self.tool == Some(Tool::SettingsPage(SettingsPage::Viewport)),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.open_app_settings(SettingsPage::Viewport, cx);
                        })),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(surface)
                    .when_some(screen, |viewport, preview| viewport.child(preview))
                    .when_some(self.live_issue.as_deref(), |viewport, issue| {
                        viewport.child(
                            div()
                                .absolute()
                                .top_3()
                                .left_3()
                                .right_3()
                                .rounded(RADIUS_CONTROL)
                                .border_1()
                                .border_color(BORDER)
                                .bg(SHELL)
                                .p(SPACE_2)
                                .text_size(TYPE_CONTROL)
                                .text_color(ERROR)
                                .child(
                                    div()
                                        .font_weight(WEIGHT_HEADING)
                                        .child("Showing the last valid project"),
                                )
                                .child(issue.to_owned())
                                .child(
                                    action("retry-reload", "Retry", false)
                                        .mt(SPACE_1)
                                        .on_click(cx.listener(|view, _, _, cx| view.refresh(cx))),
                                ),
                        )
                    })
                    // Properties open between the preview bar and the
                    // selection bar, so neither bar's controls are covered.
                    .child(self.properties_overlay(window, cx)),
            )
            .child(
                bar()
                    .min_h(CONTROL_HEIGHT + SPACE_4)
                    .border_b_0()
                    .border_t_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(TYPE_CONTROL)
                            .text_color(MUTED)
                            .when_some(hint, |line, text| line.child(text)),
                    )
                    .when(self.selected.is_some() && !previewing_screen, |bar| {
                        let title = if self.focus {
                            "Show Room"
                        } else {
                            "Focus Object"
                        };
                        bar.child(
                            action("focus-object", title, self.focus).on_click(cx.listener(
                                |view, _, _, cx| {
                                    view.focus = !view.focus;
                                    view.viewport.reset_pan();
                                    cx.notify();
                                },
                            )),
                        )
                    }),
            )
    }
}

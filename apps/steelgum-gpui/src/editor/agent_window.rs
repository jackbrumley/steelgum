//! Live replies that let an agent drive and see the whole editor window: the
//! command registry, the window state after a command, and window captures.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use anyhow::{Context as _, Result};
use gpui::{App, Bounds, Context, Pixels, Window};
use serde_json::{Value, json};

use super::ReviewWindow;
use super::workspace::{Tool, commands};
use crate::live_bridge::EditorPanel;
use crate::viewport::PendingScreenshot;
use crate::window_capture::{NativeWindow, PixelRect};

/// Where each panel was laid out in the last frame, in window pixels.
#[derive(Clone, Default)]
pub(super) struct PanelBounds {
    panels: Rc<RefCell<[Option<Bounds<Pixels>>; EditorPanel::ALL.len()]>>,
    /// The share of the scene viewport the Properties pane covered in the
    /// last complete frame, kept while the next frame records its panels.
    covered_right: Rc<Cell<f32>>,
}

impl PanelBounds {
    /// Forget the last frame's panels; the next prepaint records the visible
    /// ones. Returns whether the share Properties covers changed, so the
    /// caller draws once more with it: nothing else redraws the viewport
    /// after the pane's last animation frame.
    #[must_use]
    pub(super) fn clear(&self) -> bool {
        let covered = self.scene_covered_right();
        let changed = covered != self.covered_right.replace(covered);
        *self.panels.borrow_mut() = Default::default();
        changed
    }

    pub(super) fn record(&self, panel: EditorPanel, bounds: Option<Bounds<Pixels>>) {
        self.panels.borrow_mut()[index(panel)] = bounds;
    }

    /// The share of the scene viewport's width the Properties pane covered
    /// in the last frame, which the viewport frames around.
    pub(super) fn covered_right(&self) -> f32 {
        self.covered_right.get()
    }

    /// The share of the recorded scene's width that Properties covers, or 0
    /// when no scene was drawn.
    fn scene_covered_right(&self) -> f32 {
        let (Some(scene), Some(visible)) = (
            self.get(EditorPanel::Scene),
            self.visible(EditorPanel::Scene),
        ) else {
            return 0.;
        };
        let width = scene.size.width.0;
        if width <= 0. {
            return 0.;
        }
        (1. - visible.size.width.0 / width).clamp(0., 1.)
    }

    /// A listener for `on_children_prepainted` that records one child's bounds.
    pub(super) fn child_recorder(
        &self,
        panel: EditorPanel,
        child: usize,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let store = self.clone();
        move |children, _, _| store.record(panel, children.get(child).copied())
    }

    fn get(&self, panel: EditorPanel) -> Option<Bounds<Pixels>> {
        self.panels.borrow()[index(panel)]
    }

    /// The part of a panel a person sees. The Properties pane floats over
    /// the scene's right side, so a scene capture stops at its left edge.
    fn visible(&self, panel: EditorPanel) -> Option<Bounds<Pixels>> {
        let mut bounds = self.get(panel)?;
        if panel == EditorPanel::Scene
            && let Some(properties) = self.get(EditorPanel::Properties)
            && properties.size.width.0 > 0.
            && properties.origin.y < bounds.origin.y + bounds.size.height
            && properties.origin.y + properties.size.height > bounds.origin.y
        {
            let right = properties
                .origin
                .x
                .0
                .min(bounds.origin.x.0 + bounds.size.width.0);
            bounds.size.width = gpui::px((right - bounds.origin.x.0).max(0.));
        }
        Some(bounds)
    }
}

fn index(panel: EditorPanel) -> usize {
    panel.index()
}

/// Scale logical bounds to device pixels, or `None` when the panel is collapsed.
fn device_rect(bounds: Bounds<Pixels>, scale: f32) -> Option<PixelRect> {
    let x = (bounds.origin.x.0 * scale).round().max(0.);
    let y = (bounds.origin.y.0 * scale).round().max(0.);
    let width = (bounds.size.width.0 * scale).round();
    let height = (bounds.size.height.0 * scale).round();
    (width >= 1. && height >= 1.).then_some(PixelRect {
        x: x as u32,
        y: y as u32,
        width: width as u32,
        height: height as u32,
    })
}

impl ReviewWindow {
    pub(super) fn agent_commands(&self) -> Value {
        json!({
            "commands": commands::all().map(|command| command.describe(self)).collect::<Vec<_>>(),
            "state": self.agent_window_state(),
        })
    }

    pub(super) fn agent_run_command(
        &mut self,
        id: &str,
        arguments: &commands::Arguments,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Result<Value> {
        if let Some(refusal) = commands::find(id)?.agent_refusal(self) {
            anyhow::bail!(refusal);
        }
        self.run_command(id, arguments, window, cx)?;
        Ok(json!({"command": id, "state": self.agent_window_state()}))
    }

    /// What the person would see: open panels, selection, view, drafts and messages.
    pub(super) fn agent_window_state(&self) -> Value {
        json!({
            "project": self.agent_project(self.before),
            "tool_menu": {
                "open": self.menu_open,
                "section": self.expanded_tool.map(Tool::label),
                "search": self.search,
            },
            "properties": self.tool.map(Tool::label),
            "command_palette_open": self.palette.is_open(),
            "selected_object": self.selected,
            "selected_kind": self.selected.as_deref().map(|id| {
                if self.scene_revision().group(id).is_some() { "group" } else { "object" }
            }),
            "extra_selection": self.extra_selection,
            "viewport": {
                "revision": if self.before { "before" } else { "after" },
                "projection": if self.top_down { "2d" } else { "3d" },
                "focused": self.focus,
                "camera_moving": !self.viewport.settled(&self.viewport_view()),
            },
            "unsaved_draft": self.definitions.has_unsaved_draft(),
            "busy": self.project_busy(),
            "job": {"phase": self.job_phase(), "message": self.run_state.message()},
            "notice": self.status,
            "scene_error": self.live_issue,
            "asset_studio": self
                .asset_studio_visible()
                .then(|| self.studio.agent_state(self.settings.viewport.quality)),
            "last_project_error": self.last_project_error,
            "recent_projects": self.projects.recent.iter().enumerate().map(|(index, entry)| json!({
                "index": index,
                "name": entry.label(),
                "path": entry.worktree,
            })).collect::<Vec<_>>(),
        })
    }

    /// Read the window as drawn, or the part one panel covers.
    pub(super) fn agent_capture_window(
        &self,
        panel: Option<EditorPanel>,
        window: Option<&mut Window>,
        cx: &App,
    ) -> Result<(PendingScreenshot, Value)> {
        let window = window.context("Window capture needs the open editor window.")?;
        let native = NativeWindow::of(window, cx)?;
        let scale = window.scale_factor();
        let crop = panel
            .map(|panel| {
                self.panel_bounds
                    .visible(panel)
                    .and_then(|bounds| device_rect(bounds, scale))
                    .with_context(|| {
                        format!(
                            "The {} panel is not visible. Open it with steelgum_run_command, then capture again.",
                            panel.name()
                        )
                    })
            })
            .transpose()?;
        let size = window.viewport_size();
        let metadata = json!({
            "target": panel.map_or("window", EditorPanel::name),
            "window_size": [size.width.0, size.height.0],
            "scale_factor": scale,
            "crop": crop.map(|rect| [rect.x, rect.y, rect.width, rect.height]),
            "state": self.agent_window_state(),
        });
        Ok((Box::new(move || native.capture_png(crop)), metadata))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    #[test]
    fn panel_bounds_scale_to_device_pixels_and_skip_collapsed_panels() {
        let bounds = Bounds::new(point(px(10.), px(56.5)), size(px(258.), px(400.)));
        assert_eq!(
            device_rect(bounds, 2.),
            Some(PixelRect {
                x: 20,
                y: 113,
                width: 516,
                height: 800
            })
        );
        let collapsed = Bounds::new(point(px(900.), px(56.)), size(px(0.), px(400.)));
        assert_eq!(device_rect(collapsed, 1.), None);
        let store = PanelBounds::default();
        store.record(EditorPanel::Properties, Some(bounds));
        assert_eq!(store.get(EditorPanel::Properties), Some(bounds));
        assert!(!store.clear());
        assert_eq!(store.get(EditorPanel::Properties), None);
    }

    #[test]
    fn scene_captures_stop_at_the_properties_pane() {
        let store = PanelBounds::default();
        let scene = Bounds::new(point(px(332.), px(96.)), size(px(768.), px(580.)));
        store.record(EditorPanel::Scene, Some(scene));
        assert_eq!(store.visible(EditorPanel::Scene), Some(scene));
        let properties = Bounds::new(point(px(842.), px(96.)), size(px(258.), px(580.)));
        store.record(EditorPanel::Properties, Some(properties));
        let visible = store.visible(EditorPanel::Scene).unwrap();
        assert_eq!(visible.origin, scene.origin);
        assert_eq!(visible.size, size(px(510.), px(580.)));
        assert_eq!(store.visible(EditorPanel::Properties), Some(properties));
        // The viewport frames around the covered strip from the next frame.
        assert_eq!(store.covered_right(), 0.);
        assert!(store.clear());
        assert!((store.covered_right() - 258. / 768.).abs() < 1e-6);
        assert!(store.clear());
        assert_eq!(store.covered_right(), 0.);
        assert!(!store.clear());
    }
}

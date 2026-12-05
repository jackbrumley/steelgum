//! Ctrl+Shift+P lists the editor command registry, so a person reaches the
//! same commands an agent runs through `steelgum_run_command`.

use gpui::{
    AnyElement, Context, FocusHandle, KeyDownEvent, SharedString, Window, div, prelude::*, px,
};
use serde_json::Map;

use super::commands::{self, Command};
use crate::editor::ReviewWindow;
use crate::ui::tokens::{
    BORDER, MUTED, PANEL, RADIUS_CONTROL, RADIUS_SMALL, SELECTED, SPACE_1, SPACE_2, SPACE_3,
    TOOLBAR_HEIGHT, TYPE_CONTROL,
};
use crate::ui::{LineInput, note};
use steelgum_platform::error_chain::ErrorChain;

const PALETTE_ID: &str = "workspace.command_palette";
const VISIBLE_ROWS: usize = 12;

pub(in crate::editor) struct CommandPalette {
    open: bool,
    query: LineInput,
    highlighted: usize,
    focus: FocusHandle,
}

impl CommandPalette {
    pub(in crate::editor) fn new(cx: &mut Context<ReviewWindow>) -> Self {
        Self {
            open: false,
            query: LineInput::new(String::new()),
            highlighted: 0,
            focus: cx.focus_handle(),
        }
    }

    pub(in crate::editor) fn is_open(&self) -> bool {
        self.open
    }
}

/// Every search term must appear in the title or the ID.
fn matches(command: &Command, query: &str) -> bool {
    let title = command.title.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|term| title.contains(term) || command.id.contains(term))
}

impl ReviewWindow {
    pub(in crate::editor) fn toggle_command_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.open {
            self.close_command_palette(window, cx);
            return;
        }
        let palette = &mut self.palette;
        palette.open = true;
        palette.query = LineInput::new(String::new());
        palette.highlighted = 0;
        palette.focus.focus(window, cx);
        cx.notify();
    }

    fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.palette.open = false;
        self.workspace_focus.focus(window, cx);
        cx.notify();
    }

    /// Enabled commands that need no argument and match the typed query.
    fn palette_matches(&self) -> Vec<&'static Command> {
        let query = self.palette.query.text();
        commands::all()
            .filter(|command| {
                command.id != PALETTE_ID
                    && command.takes_no_input()
                    && command.is_enabled(self)
                    && matches(command, query)
            })
            .collect()
    }

    fn run_palette_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.close_command_palette(window, cx);
        if let Err(error) = self.run_command(id, &Map::new(), Some(window), cx) {
            self.status = Some(ErrorChain(error.as_ref()).to_string());
        }
        cx.notify();
    }

    pub(in crate::editor) fn handle_palette_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.palette.open || !self.palette.focus.is_focused(window) {
            return false;
        }
        let stroke = &event.keystroke;
        let count = self.palette_matches().len();
        match stroke.key.as_str() {
            "escape" => self.close_command_palette(window, cx),
            "enter" => {
                let chosen = self
                    .palette_matches()
                    .get(self.palette.highlighted.min(count.saturating_sub(1)))
                    .map(|command| command.id);
                if let Some(id) = chosen {
                    self.run_palette_command(id, window, cx);
                }
            }
            "down" if count > 0 => {
                self.palette.highlighted = (self.palette.highlighted + 1) % count;
            }
            "up" if count > 0 => {
                self.palette.highlighted = (self.palette.highlighted + count - 1) % count;
            }
            _ if commands::for_shortcut(stroke, true).is_some_and(|c| c.id == PALETTE_ID) => {
                self.close_command_palette(window, cx);
            }
            _ if self.palette.query.handle_key(stroke, cx) => self.palette.highlighted = 0,
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(in crate::editor) fn command_palette(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.palette.open {
            return None;
        }
        let found = self.palette_matches();
        let highlighted = self.palette.highlighted.min(found.len().saturating_sub(1));
        let rows = found
            .iter()
            .take(VISIBLE_ROWS)
            .enumerate()
            .map(|(index, command)| {
                let id = command.id;
                div()
                    .id(SharedString::from(format!("command-{id}")))
                    .flex()
                    .items_center()
                    .gap(SPACE_2)
                    .px(SPACE_2)
                    .py(SPACE_1)
                    .rounded(RADIUS_SMALL)
                    .cursor_pointer()
                    .when(index == highlighted, |row| row.bg(SELECTED))
                    .hover(|row| row.bg(SELECTED))
                    .child(div().flex_1().min_w_0().truncate().child(command.title))
                    .when_some(command.shortcut_label(), |row, keys| {
                        row.child(note(keys).flex_none())
                    })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.run_palette_command(id, window, cx);
                    }))
            })
            .collect::<Vec<_>>();
        let panel = div()
            .id("command-palette")
            .occlude()
            .w(px(520.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .p(SPACE_3)
            .bg(PANEL)
            .border_1()
            .border_color(BORDER)
            .rounded(RADIUS_CONTROL)
            .text_size(TYPE_CONTROL)
            .child(self.palette.query.element(
                ("command-palette-query", "Run a command"),
                &self.palette.focus,
                true,
                window,
                cx,
                |view| Some(&mut view.palette.query),
            ))
            .children(rows)
            .when(found.is_empty(), |panel| {
                panel.child(note("No enabled command matches."))
            })
            .when(found.len() > VISIBLE_ROWS, |panel| {
                panel.child(div().text_color(MUTED).child(format!(
                    "{} more. Type to narrow the list.",
                    found.len() - VISIBLE_ROWS
                )))
            })
            .on_mouse_down_out(cx.listener(|view, _, window, cx| {
                view.close_command_palette(window, cx);
            }));
        Some(
            div()
                .absolute()
                .top(TOOLBAR_HEIGHT + SPACE_2)
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px(SPACE_3)
                .child(panel)
                .into_any_element(),
        )
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::Arc;

    use gpui::{AppContext, HeadlessAppContext, Keystroke, current_headless_renderer, size};
    use gpui_wgpu::CosmicTextSystem;

    use super::*;
    use crate::editor::{Project, Tool};

    #[test]
    #[ignore = "requires an available Vulkan adapter"]
    fn palette_runs_the_highlighted_command() -> anyhow::Result<()> {
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(CosmicTextSystem::new("sans-serif")),
            Arc::new(()),
            current_headless_renderer,
        );
        let project = Project::demo(crate::demo()?);
        let window = app.open_window(size(px(1100.), px(720.)), |window, cx| {
            cx.new(|cx| {
                let mut view = ReviewWindow::new(project, cx);
                view.focus(window, cx);
                view
            })
        })?;
        for key in ["ctrl-shift-p", "w", "a", "r", "n", "enter"] {
            app.update_window(window.into(), |_, window, cx| {
                assert!(
                    window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx),
                    "{key}"
                );
            })?;
        }
        app.update(|cx| {
            window.update(cx, |view, _, _| {
                assert!(!view.palette.is_open());
                assert!(view.expanded_tool == Some(Tool::Warnings));
            })
        })?;
        Ok(())
    }

    #[test]
    fn palette_search_matches_every_term_in_title_or_id() {
        let undo = commands::find("history.undo").unwrap();
        assert!(matches(undo, ""));
        assert!(matches(undo, "UNDO"));
        assert!(matches(undo, "scene undo"));
        assert!(matches(undo, "history"));
        assert!(!matches(undo, "undo redo"));
    }
}

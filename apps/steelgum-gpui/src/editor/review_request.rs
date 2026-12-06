use crate::ui::tokens::{ACCENT, MUTED, SPACE_1, SPACE_2, TEXT};
use crate::ui::{Icon, action, field_frame, focus_text_field, note, pending_button};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use anyhow::Context as _;

use gpui::{AnyElement, ClipboardItem, Context, KeyDownEvent, Window, div, prelude::*};
use steelgum::SceneObject;

use super::object_rename::object_label;

use super::{Project, ReviewWindow, label};
use steelgum_platform::error_chain::ErrorChain;

#[derive(Default)]
pub(super) struct ReviewDraft {
    expanded: bool,
    note: String,
    replace: bool,
    copied: bool,
    include_screenshot: bool,
    pending_capture: Option<Rc<()>>,
    copy_error: Option<String>,
}

impl ReviewWindow {
    pub(super) fn review_request_control(&self, cx: &mut Context<Self>) -> AnyElement {
        let draft = &self.review_draft;
        let edit = self.review_focus.clone();
        div()
            .mt(SPACE_2)
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .when(!draft.expanded, |pane| {
                pane.child(
                    action("flag-object", "Flag for Review", false).on_click(cx.listener(
                        |view, _, window, cx| {
                            view.review_draft.expanded = true;
                            view.review_focus.focus(window, cx);
                            cx.notify();
                        },
                    )),
                )
            })
            .when(draft.expanded, |pane| {
                pane.child(
                    focus_text_field(
                        field_frame("review-note"),
                        &edit,
                        "Review note",
                        draft.note.clone(),
                        true,
                    )
                    .on_click(
                        cx.listener(|view, _, window, cx| view.review_focus.focus(window, cx)),
                    )
                    .text_color(if draft.note.is_empty() { MUTED } else { TEXT })
                    .child(if draft.note.is_empty() {
                        "Add a note (optional)".to_owned()
                    } else {
                        draft.note.clone()
                    }),
                )
                .child(
                    action(
                        "include-screenshot",
                        div()
                            .flex()
                            .items_center()
                            .gap(SPACE_1)
                            .when(draft.include_screenshot, |label| {
                                label.child(Icon::Check.element(ACCENT))
                            })
                            .child("Include viewport screenshot"),
                        draft.include_screenshot,
                    )
                    .aria_toggled(if draft.include_screenshot {
                        gpui::accesskit::Toggled::True
                    } else {
                        gpui::accesskit::Toggled::False
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.review_draft.include_screenshot =
                            !view.review_draft.include_screenshot;
                        view.review_draft.clear_copy();
                        cx.notify();
                    })),
                )
                .child(if draft.pending_capture.is_some() {
                    pending_button("copy-review-request", "Saving screenshot…")
                } else {
                    action("copy-review-request", "Save Flag and Copy", false)
                        .on_click(cx.listener(|view, _, _, cx| view.copy_review_request(cx)))
                })
                .when(draft.copied, |pane| {
                    pane.child(note(if draft.include_screenshot {
                        "Flag saved for agents and copied with the PNG path."
                    } else {
                        "Flag saved for agents and copied to the clipboard."
                    }))
                })
                .when_some(draft.copy_error.as_ref(), |pane, error| {
                    pane.child(note(error.clone()))
                })
            })
            .into_any_element()
    }

    pub(super) fn handle_review_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.review_draft.expanded || !self.review_focus.is_focused(window) {
            return false;
        }
        let draft = &mut self.review_draft;
        let stroke = &event.keystroke;
        let command = stroke.modifiers.control || stroke.modifiers.platform;
        match stroke.key.as_str() {
            "escape" => {
                draft.expanded = false;
                draft.clear_copy();
                self.workspace_focus.focus(window, cx);
            }
            "enter" => self.copy_review_request(cx),
            "a" if command => draft.replace = true,
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    draft.insert(&text);
                }
            }
            "backspace" => {
                if std::mem::take(&mut draft.replace) {
                    draft.note.clear();
                } else {
                    draft.note.pop();
                }
                draft.clear_copy();
            }
            _ if !command => {
                let Some(text) = &stroke.key_char else {
                    return false;
                };
                draft.insert(text);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// Press **Save Flag and Copy** for the selected object, as
    /// `review.save_flag` does, optionally replacing the note first.
    pub(super) fn save_flag_from_command(
        &mut self,
        note: Option<&str>,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.review_draft.pending_capture.is_none(),
            "A flag screenshot is still saving."
        );
        let draft = &mut self.review_draft;
        draft.expanded = true;
        if let Some(note) = note {
            draft.note.clear();
            draft.replace = false;
            draft.insert(note);
        }
        self.copy_review_request(cx);
        Ok(())
    }

    fn copy_review_request(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.as_deref() else {
            return;
        };
        if self.review_draft.pending_capture.is_some() {
            return;
        }
        let request = self
            .project
            .review_request(id, &self.review_draft.note, self.before);
        self.review_draft.clear_copy();
        if !self.review_draft.include_screenshot {
            let saved = self.save_flag(id, &request, None);
            cx.write_to_clipboard(ClipboardItem::new_string(request));
            self.review_draft.copied = true;
            self.review_draft.copy_error = saved.err();
            cx.notify();
            return;
        }
        let id = id.to_owned();

        let capture = self.viewport.capture(&self.viewport_view());
        let capture = match capture {
            Ok(capture) => capture,
            Err(error) => {
                self.review_draft.copy_error = Some(ErrorChain(error.as_ref()).to_string());
                cx.notify();
                return;
            }
        };
        let token = Rc::new(());
        self.review_draft.pending_capture = Some(Rc::clone(&token));
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let task = cx.background_executor().spawn(async move {
                let png = capture()?;
                let mut file = tempfile::Builder::new()
                    .prefix("steelgum-review-")
                    .suffix(".png")
                    .tempfile()
                    .context("Could not create a viewport screenshot file")?;
                file.write_all(&png)
                    .context("Could not save the viewport screenshot")?;
                Ok::<_, anyhow::Error>(file)
            });
            let result = task.await;
            let _ = entity.update(cx, |view, cx| {
                let draft = &mut view.review_draft;
                if !draft
                    .pending_capture
                    .as_ref()
                    .is_some_and(|pending| Rc::ptr_eq(pending, &token))
                {
                    return;
                }
                draft.pending_capture = None;
                match result.and_then(|file| {
                    file.keep()
                        .context("Could not keep the viewport screenshot")
                }) {
                    Ok((_, path)) => {
                        let mut request = request;
                        let _ = writeln!(
                            request,
                            "\nViewport screenshot (attach or open this PNG): {}",
                            path.display()
                        );
                        let saved = view.save_flag(&id, &request, Some(path));
                        cx.write_to_clipboard(ClipboardItem::new_string(request));
                        view.review_draft.copied = true;
                        view.review_draft.copy_error = saved.err();
                    }
                    Err(error) => draft.copy_error = Some(ErrorChain(error.as_ref()).to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl ReviewWindow {
    /// Save the flag where `steelgum_flags` can read it. The built-in example has no worktree.
    fn save_flag(
        &self,
        id: &str,
        request: &str,
        screenshot: Option<PathBuf>,
    ) -> Result<(), String> {
        let Some((repo, scene)) = &self.project.source else {
            return Ok(());
        };
        let saved = crate::user_dirs::state()
            .context("No Steelgum state directory is available")
            .and_then(|state| {
                let worktree = repo
                    .canonicalize()
                    .with_context(|| format!("Could not open {}", repo.display()))?;
                crate::review_flags::record(
                    &state,
                    &worktree,
                    crate::review_flags::NewFlag {
                        scene: scene.clone(),
                        object_id: id.to_owned(),
                        object_uuid: self.scene_revision().object(id).map(|object| object.uuid),
                        note: self.review_draft.note.trim().to_owned(),
                        revision: if self.before { "before" } else { "after" },
                        request: request.to_owned(),
                        screenshot,
                    },
                )
            });
        saved.map(drop).map_err(|error| {
            format!(
                "Copied, but the flag was not saved for agents: {}",
                ErrorChain(error.as_ref())
            )
        })
    }
}

impl ReviewDraft {
    pub(super) fn has_uncopied_note(&self) -> bool {
        !self.copied && !self.note.trim().is_empty()
    }

    fn clear_copy(&mut self) {
        self.copied = false;
        self.pending_capture = None;
        self.copy_error = None;
    }

    fn insert(&mut self, text: &str) {
        if std::mem::take(&mut self.replace) {
            self.note.clear();
        }
        self.note.extend(
            text.chars()
                .map(|ch| if ch.is_whitespace() { ' ' } else { ch })
                .filter(|ch| !ch.is_control())
                .take(512_usize.saturating_sub(self.note.chars().count())),
        );
        self.clear_copy();
    }
}

impl Project {
    pub(super) fn review_request(&self, id: &str, note: &str, before: bool) -> String {
        let old = self.review.before().object(id);
        let new = self.review.after().object(id);
        let object = if before { old.or(new) } else { new.or(old) };
        let title = object.map_or_else(|| label(id), object_label);
        let mut request = format!("Review {title} in Steelgum.\n");
        if !note.trim().is_empty() {
            let _ = writeln!(request, "\nReview note\n{}", note.trim());
        }
        if let Some((repo, path)) = &self.source {
            let _ = writeln!(
                request,
                "\nWorktree: {}\nScene: {}",
                repo.display(),
                path.display()
            );
        } else {
            request.push_str("\nScene: examples/door-game/scenes/room.json (built-in example)\n");
        }
        let _ = writeln!(request, "Object ID: {id}");
        if let Some(base) = self.review.base_revision() {
            let _ = writeln!(request, "Git base: {base}");
        }
        let _ = writeln!(
            request,
            "Revision viewed: {}\n",
            if before { "Before" } else { "After" }
        );
        match (old, new) {
            (Some(old), Some(new)) => {
                request.push_str("Object diff (before → after)\n");
                let start = request.len();
                write_diff(&mut request, "name", &old.name, &new.name);
                write_diff(&mut request, "center", &old.center, &new.center);
                write_diff(&mut request, "size", &old.size, &new.size);
                write_diff(&mut request, "color", &old.color, &new.color);
                write_diff(&mut request, "blocks", &old.blocks, &new.blocks);
                write_diff(&mut request, "behavior", &old.behavior, &new.behavior);
                if request.len() == start {
                    request.push_str("No authored changes.\n");
                    write_object(&mut request, "", new);
                }
            }
            (None, Some(new)) => {
                request.push_str("Object added\n");
                write_object(&mut request, "+ ", new);
            }
            (Some(old), None) => {
                request.push_str("Object removed\n");
                write_object(&mut request, "- ", old);
            }
            (None, None) => {}
        }
        request
    }
}

fn write_diff<T: PartialEq + std::fmt::Debug>(output: &mut String, field: &str, old: &T, new: &T) {
    if old != new {
        let _ = writeln!(output, "- {field}: {old:?}\n+ {field}: {new:?}");
    }
}

fn write_object(output: &mut String, prefix: &str, object: &SceneObject) {
    if let Some(name) = &object.name {
        let _ = writeln!(output, "{prefix}name: {name:?}");
    }
    let _ = writeln!(
        output,
        "{prefix}center: {:?}\n{prefix}size: {:?}\n{prefix}color: {:?}\n{prefix}blocks: {:?}",
        object.center, object.size, object.color, object.blocks,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_request_includes_the_selected_object_and_its_changes() {
        let project = Project::demo(crate::demo().unwrap());
        let request = project.review_request("plate", "Check the edge", true);
        for expected in [
            "Check the edge",
            "Object ID: plate",
            "Revision viewed: Before",
            "- color: [45, 149, 236]",
            "+ color: [224, 69, 81]",
        ] {
            assert!(request.contains(expected), "{request}");
        }
        assert!(!request.contains("size:"));
    }
}

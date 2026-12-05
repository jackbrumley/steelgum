use crate::ui::tokens::{SPACE_1, SPACE_2};
use crate::ui::{LineInput, action, note};
use std::rc::Rc;

use gpui::{AnyElement, Context, KeyDownEvent, Window, div, prelude::*};
use steelgum::{
    MAX_DISPLAY_NAME_LENGTH, SceneObject,
    scene_edit::{SceneEdit, apply_scene_edit},
};

use super::{ReviewWindow, Tool, label};
use steelgum_platform::error_chain::ErrorChain;

pub(super) struct RenameDraft {
    object_id: String,
    expected: String,
    original_name: String,
    name: LineInput,
    saving: bool,
    issue: Option<String>,
    token: Rc<()>,
}

impl ReviewWindow {
    pub(super) fn rename_control(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let selected = self.selected.as_deref()?;
        if self.before
            || self.project.review.working_text().is_none()
            || (self.project.review.after().object(selected).is_none()
                && self.project.review.after().group(selected).is_none())
        {
            return None;
        }
        let control = if let Some(draft) = &self.rename {
            div()
                .mt(SPACE_2)
                .flex()
                .flex_col()
                .gap(SPACE_1)
                .child(if draft.saving {
                    note("Saving name…")
                } else {
                    note("Enter to save · Esc to cancel")
                })
                .when_some(draft.issue.as_ref(), |row, issue| {
                    row.child(note(issue.clone()))
                })
                .into_any_element()
        } else {
            action("rename-object", "Rename (F2)", false)
                .mt(SPACE_2)
                .on_click(cx.listener(|view, _, window, cx| {
                    view.begin_rename(window, cx);
                }))
                .into_any_element()
        };
        Some(control)
    }

    pub(super) fn rename_field(
        &self,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let draft = self
            .rename
            .as_ref()
            .filter(|draft| draft.object_id == id && !self.before)?;
        Some(
            draft
                .name
                .element(
                    ("object-name", "Display name"),
                    &self.rename_focus,
                    !draft.saving,
                    window,
                    cx,
                    |view| view.rename.as_mut().map(|draft| &mut draft.name),
                )
                .into_any_element(),
        )
    }

    fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.before || self.loading || self.project.source.is_none() {
            return false;
        }
        if self.rename.is_some() {
            self.rename_focus.focus(window, cx);
            return true;
        }
        let scene = self.project.review.after();
        let Some(((id, name), expected)) = self
            .selected
            .as_deref()
            .and_then(|id| {
                scene
                    .object(id)
                    .map(object_label)
                    .or_else(|| scene.group(id).map(|group| group.name.clone()))
                    .map(|name| (id.to_owned(), name))
            })
            .zip(self.project.review.working_text())
        else {
            return false;
        };
        self.rename = Some(RenameDraft {
            object_id: id,
            expected: expected.to_owned(),
            original_name: name.clone(),
            name: LineInput::limited(name, MAX_DISPLAY_NAME_LENGTH, |_| true),
            saving: false,
            issue: None,
            token: Rc::new(()),
        });
        self.reveal_selected_object();
        self.rename_focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(super) fn handle_object_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.expanded_tool != Some(Tool::Objects) && self.tool != Some(Tool::Objects) {
            return false;
        }
        let stroke = &event.keystroke;
        if self.rename_focus.is_focused(window) && self.rename.is_some() {
            return self.edit_rename(event, window, cx);
        }
        if self.search_focus.is_focused(window)
            || self.review_focus.is_focused(window)
            || stroke.modifiers.control
            || stroke.modifiers.platform
            || stroke.modifiers.alt
        {
            return false;
        }
        if stroke.key == "f2" {
            return self.tool == Some(Tool::Objects) && self.begin_rename(window, cx);
        }
        if !self.objects_focus.contains_focused(window, cx) {
            return false;
        }
        let objects = self.object_entries();
        if objects.is_empty() {
            return false;
        }
        let current = self
            .selected
            .as_ref()
            .and_then(|id| objects.iter().position(|entry| &entry.id == id));
        let next = match stroke.key.as_str() {
            "up" => current.map_or(objects.len() - 1, |index| index.saturating_sub(1)),
            "down" => current.map_or(0, |index| (index + 1).min(objects.len() - 1)),
            "home" => 0,
            "end" => objects.len() - 1,
            _ => return false,
        };
        let id = objects[next].id.clone();
        self.show_tool(Tool::Objects);
        self.select_object(id, cx);
        self.objects_focus.focus(window, cx);
        true
    }

    fn edit_rename(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(draft) = self.rename.as_mut() else {
            return false;
        };
        if draft.saving {
            return false;
        }
        let stroke = &event.keystroke;
        match stroke.key.as_str() {
            "escape" => {
                self.rename = None;
                self.objects_focus.focus(window, cx);
            }
            "enter" => self.save_object_name(window, cx),
            _ => {
                if !draft.name.handle_key(stroke, cx) {
                    return false;
                }
                draft.issue = None;
            }
        }
        cx.notify();
        true
    }

    fn save_object_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.definitions.writing {
            return;
        }
        let Some(draft) = self.rename.as_mut() else {
            return;
        };
        let Some(source) = self.project.source.clone() else {
            return;
        };
        if draft.name.text().trim() == draft.original_name {
            self.rename = None;
            self.objects_focus.focus(window, cx);
            cx.notify();
            return;
        }
        let disk_source = source.clone();
        let name = draft.name.text().to_owned();
        let object_id = draft.object_id.clone();
        let expected = draft.expected.clone();
        let token = Rc::clone(&draft.token);
        draft.saving = true;
        self.definitions.writing = true;
        draft.issue = None;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    apply_scene_edit(
                        &disk_source.0,
                        &disk_source.1,
                        &expected,
                        SceneEdit::Rename {
                            id: object_id,
                            name,
                        },
                    )
                })
                .await;
            let _ = cx.update(|window, cx| {
                let _ = view.update(cx, |view, cx| {
                    view.definitions.writing = false;
                    if view.project.source.as_ref() != Some(&source) {
                        return;
                    }
                    let still_editing = view
                        .rename
                        .as_ref()
                        .is_some_and(|draft| Rc::ptr_eq(&token, &draft.token));
                    match result {
                        Ok(receipt) => {
                            view.record_scene_edit(receipt, "rename");
                            if still_editing {
                                view.rename = None;
                                view.objects_focus.focus(window, cx);
                            }
                            view.refresh(cx);
                        }
                        Err(error) => {
                            if let Some(draft) = view.rename.as_mut().filter(|_| still_editing) {
                                draft.saving = false;
                                draft.issue = Some(ErrorChain(&error).to_string());
                            } else {
                                view.status = Some(ErrorChain(&error).to_string());
                            }
                            cx.notify();
                        }
                    }
                });
            });
        })
        .detach();
    }
}

impl RenameDraft {
    pub(super) fn saving(&self) -> bool {
        self.saving
    }

    pub(super) fn has_changes(&self) -> bool {
        self.name.text() != self.original_name
    }
}

pub(super) fn object_label(object: &SceneObject) -> String {
    object.name.clone().unwrap_or_else(|| label(&object.id))
}

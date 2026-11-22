//! Object groups in the Objects list and the Properties pane.

use std::collections::HashSet;

use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, KeyDownEvent, SharedString, Window, div,
    prelude::*,
};
use steelgum::SceneObject;
use steelgum::scene_edit::{GroupEdit, SceneEdit};

use super::definitions::scene_authoring::parse_vector;
use super::object_rename::object_label;
use super::workspace::matches_entry;
use super::{ReviewWindow, Tool};
use crate::ui::tokens::{SPACE_1, SPACE_2, TYPE_CONTROL, WEIGHT_HEADING};
use crate::ui::{LineInput, action, note, sidebar_folder_item, sidebar_item, sidebar_row};

/// Fold state and the position draft for groups. Groups start folded.
#[derive(Default)]
pub(super) struct GroupState {
    expanded: HashSet<String>,
    position: Option<PositionDraft>,
}

struct PositionDraft {
    group: String,
    field: LineInput,
    focus: FocusHandle,
    issue: Option<String>,
}

/// One row in the Objects list.
pub(super) struct ObjectEntry {
    pub(super) id: String,
    pub(super) kind: EntryKind,
}

pub(super) enum EntryKind {
    Group { expanded: bool },
    Object { nested: bool },
}

impl ReviewWindow {
    /// The Objects list rows in scene order. A group appears at its first
    /// member and lists its members below it while expanded. A group also
    /// expands while a search matches or one of its members is selected.
    pub(super) fn object_entries(&self) -> Vec<ObjectEntry> {
        let scene = self.scene_revision();
        let query = self.child_query(Tool::Objects);
        let matches =
            |object: &SceneObject| matches_entry(&object_label(object), &object.id, &query);
        let mut entries = Vec::new();
        let mut listed = HashSet::new();
        for object in scene.objects() {
            let Some(group) = scene.group_of(&object.id) else {
                if matches(object) {
                    entries.push(ObjectEntry {
                        id: object.id.clone(),
                        kind: EntryKind::Object { nested: false },
                    });
                }
                continue;
            };
            if !listed.insert(group.id.as_str()) {
                continue;
            }
            let named = matches_entry(&group.name, &group.id, &query);
            let shown: Vec<&SceneObject> = group
                .members
                .iter()
                .filter_map(|member| scene.object(member))
                .filter(|member| named || matches(member))
                .collect();
            if shown.is_empty() {
                continue;
            }
            let expanded = !query.is_empty()
                || self.groups.expanded.contains(&group.id)
                || self
                    .selected
                    .as_ref()
                    .is_some_and(|selected| group.members.contains(selected));
            entries.push(ObjectEntry {
                id: group.id.clone(),
                kind: EntryKind::Group { expanded },
            });
            if expanded {
                entries.extend(shown.into_iter().map(|member| ObjectEntry {
                    id: member.id.clone(),
                    kind: EntryKind::Object { nested: true },
                }));
            }
        }
        entries
    }

    pub(super) fn group_row(&self, id: &str, expanded: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(group) = self.scene_revision().group(id) else {
            return div().into_any_element();
        };
        let active = self.tool == Some(Tool::Objects) && self.selected.as_deref() == Some(id);
        let (select, toggle) = (id.to_owned(), id.to_owned());
        sidebar_folder_item(
            SharedString::from(format!("group-{id}")),
            SharedString::from(format!("group-fold-{id}")),
            expanded,
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(SPACE_1)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(group.name.clone()),
                )
                .child(note(group.members.len().to_string()).flex_none()),
            active,
            cx.listener(move |view, _: &ClickEvent, _, cx| {
                if !view.groups.expanded.remove(&toggle) {
                    view.groups.expanded.insert(toggle.clone());
                }
                cx.notify();
            }),
        )
        .tooltip(crate::ui::text_tooltip(format!(
            "{} · {} objects",
            group.name,
            group.members.len()
        )))
        .tab_stop(self.menu_open)
        .on_click(cx.listener(move |view, _: &ClickEvent, window, cx| {
            view.show_tool(Tool::Objects);
            view.select_object(select.clone(), cx);
            view.objects_focus.focus(window, cx);
        }))
        .into_any_element()
    }

    /// Properties for a selected group: its members, position and actions.
    pub(super) fn group_details(
        &self,
        id: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let scene = self.scene_revision();
        let group = scene.group(id)?;
        let (center, size) = scene.group_bounds(id)?;
        let editable = !self.before
            && self.tool == Some(Tool::Objects)
            && self.project.review.working_text().is_some();
        let members = group
            .members
            .iter()
            .filter_map(|member| scene.object(member));
        let pane = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(
                div()
                    .truncate()
                    .text_size(TYPE_CONTROL)
                    .child(group.name.clone()),
            )
            .child(note(format!(
                "Group · {} objects · ID {}",
                group.members.len(),
                group.id
            )))
            .child(note(format!("Position · {}", vector(center))))
            .child(note(format!("Size · {}", vector(size))))
            .child(
                div()
                    .font_weight(WEIGHT_HEADING)
                    .text_size(TYPE_CONTROL)
                    .mt(SPACE_2)
                    .child("Members"),
            )
            .children(members.map(|member| {
                let select = member.id.clone();
                sidebar_item(
                    SharedString::from(format!("group-member-{}", member.id)),
                    object_label(member),
                    false,
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.select_object(select.clone(), cx);
                }))
            }));
        if !editable {
            return Some(pane.into_any_element());
        }
        let draft = self
            .groups
            .position
            .as_ref()
            .filter(|draft| draft.group == id);
        let pane = match draft {
            Some(draft) => {
                pane.child(note("Position (X, Y, Z)").mt(SPACE_2))
                    .child(
                        draft
                            .field
                            .element(
                                ("group-position", "Group position"),
                                &draft.focus,
                                !self.definitions.writing,
                                window,
                                cx,
                                |view| view.groups.position.as_mut().map(|draft| &mut draft.field),
                            )
                            .on_key_down(cx.listener(Self::group_position_key)),
                    )
                    .when_some(draft.issue.clone(), |pane, issue| pane.child(note(issue)))
                    .child(
                        div()
                            .flex()
                            .gap(SPACE_2)
                            .child(action("apply-group-position", "Apply", false).on_click(
                                cx.listener(|view, _, _, cx| view.apply_group_position(cx)),
                            ))
                            .child(action("cancel-group-position", "Cancel", false).on_click(
                                cx.listener(|view, _, window, cx| {
                                    view.cancel_group_position(window, cx)
                                }),
                            )),
                    )
            }
            None => {
                let (moving, duplicate, ungroup) = (id.to_owned(), id.to_owned(), id.to_owned());
                pane.child(
                    div()
                        .mt(SPACE_2)
                        .flex()
                        .flex_wrap()
                        .gap(SPACE_1)
                        .child(
                            action("move-group", "Move Group", false).on_click(cx.listener(
                                move |view, _, window, cx| {
                                    view.begin_group_position(&moving, window, cx)
                                },
                            )),
                        )
                        .child(
                            action("duplicate-group", "Duplicate Group", false).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.queue_scene_edit(
                                        SceneEdit::Group(GroupEdit::Duplicate {
                                            group: duplicate.clone(),
                                        }),
                                        cx,
                                    );
                                }),
                            ),
                        )
                        .child(action("ungroup", "Ungroup", false).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.queue_scene_edit(
                                    SceneEdit::Group(GroupEdit::Ungroup {
                                        group: ungroup.clone(),
                                    }),
                                    cx,
                                );
                            },
                        ))),
                )
                .when_some(self.rename_field(id, window, cx), |pane, input| {
                    pane.child(input)
                })
                .when_some(self.rename_control(cx), |pane, control| pane.child(control))
            }
        };
        Some(pane.into_any_element())
    }

    /// Group controls for a selected object: join, leave or start a group.
    pub(super) fn object_group_controls(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.before
            || self.tool != Some(Tool::Objects)
            || self.project.review.working_text().is_none()
        {
            return None;
        }
        let scene = self.project.review.after();
        scene.object(id)?;
        let pane = div().mt(SPACE_2).flex().flex_col().gap(SPACE_1).child(
            div()
                .font_weight(WEIGHT_HEADING)
                .text_size(TYPE_CONTROL)
                .child("Group"),
        );
        let assign = |group: Option<String>| {
            let object = id.to_owned();
            cx.listener(move |view: &mut Self, _: &ClickEvent, _, cx| {
                view.queue_scene_edit(
                    SceneEdit::Group(GroupEdit::Assign {
                        object: object.clone(),
                        group: group.clone(),
                    }),
                    cx,
                );
            })
        };
        if let Some(group) = scene.group_of(id) {
            let select = group.id.clone();
            return Some(
                pane.child(note(group.name.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(SPACE_1)
                            .child(action("select-group", "Select Group", false).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.select_object(select.clone(), cx)
                                }),
                            ))
                            .child(
                                action("leave-group", "Remove from Group", false)
                                    .on_click(assign(None)),
                            ),
                    )
                    .into_any_element(),
            );
        }
        let create = id.to_owned();
        let pane = pane
            .child(note("Not in a group"))
            .child(
                action("new-group", "New Group", false).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.queue_scene_edit(
                            SceneEdit::Group(GroupEdit::Create {
                                object: create.clone(),
                            }),
                            cx,
                        );
                    },
                )),
            )
            .when(!scene.groups().is_empty(), |pane| {
                pane.child(note("Add to"))
            })
            .children(scene.groups().iter().map(|group| {
                sidebar_row(
                    SharedString::from(format!("join-group-{}", group.id)),
                    group.name.clone(),
                    false,
                )
                .on_click(assign(Some(group.id.clone())))
            }));
        Some(pane.into_any_element())
    }

    fn begin_group_position(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.before || self.definitions.writing {
            return;
        }
        let Some((center, _)) = self.project.review.after().group_bounds(id) else {
            return;
        };
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.groups.position = Some(PositionDraft {
            group: id.to_owned(),
            field: LineInput::new(vector(center)),
            focus,
            issue: None,
        });
        cx.notify();
    }

    fn group_position_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.definitions.writing {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.cancel_group_position(window, cx),
            "enter" => self.apply_group_position(cx),
            _ => {
                let Some(draft) = &mut self.groups.position else {
                    return;
                };
                if !draft.field.handle_key(&event.keystroke, cx) {
                    return;
                }
                draft.issue = None;
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    fn cancel_group_position(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.groups.position = None;
        self.workspace_focus.focus(window, cx);
        cx.notify();
    }

    /// Move every member so the group's bounds centre lands on the entered position.
    fn apply_group_position(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = &mut self.groups.position else {
            return;
        };
        let Some((center, _)) = self.project.review.after().group_bounds(&draft.group) else {
            self.groups.position = None;
            cx.notify();
            return;
        };
        let target = match parse_vector(draft.field.text()) {
            Ok(target) => target,
            Err(issue) => {
                draft.issue = Some(issue.into());
                cx.notify();
                return;
            }
        };
        let offset: [f32; 3] = std::array::from_fn(|axis| target[axis] - center[axis]);
        let group = draft.group.clone();
        self.groups.position = None;
        if offset != [0.; 3] {
            self.queue_scene_edit(SceneEdit::Group(GroupEdit::Move { group, offset }), cx);
        }
        cx.notify();
    }
}

fn vector([x, y, z]: [f32; 3]) -> String {
    format!("{x}, {y}, {z}")
}

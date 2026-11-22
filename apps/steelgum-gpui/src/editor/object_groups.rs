//! Object groups in the Objects list and the Properties pane.

use std::collections::HashSet;

use gpui::{
    AnyElement, ClickEvent, Context, FocusHandle, KeyDownEvent, SharedString, Window, div,
    prelude::*,
};
use steelgum::Scene;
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
    Group { expanded: bool, depth: usize },
    Object { depth: usize },
}

impl ReviewWindow {
    /// The Objects list rows in scene order. Each top-level group appears at
    /// its first object and lists its members, nested groups included, while
    /// expanded. A group also expands while a search matches inside it or
    /// while something inside it is selected.
    pub(super) fn object_entries(&self) -> Vec<ObjectEntry> {
        let scene = self.scene_revision();
        let query = self.child_query(Tool::Objects);
        let mut entries = Vec::new();
        let mut listed = HashSet::new();
        for object in scene.objects() {
            let mut top = object.id.as_str();
            while let Some(parent) = scene.group_of(top) {
                top = &parent.id;
            }
            if listed.insert(top) {
                self.push_entry(scene, top, 0, &query, &mut entries);
            }
        }
        entries
    }

    fn push_entry(
        &self,
        scene: &Scene,
        id: &str,
        depth: usize,
        query: &str,
        entries: &mut Vec<ObjectEntry>,
    ) {
        if scene.object(id).is_some() {
            if matches_item(scene, id, query) {
                entries.push(ObjectEntry {
                    id: id.to_owned(),
                    kind: EntryKind::Object { depth },
                });
            }
            return;
        }
        let Some(group) = scene.group(id) else {
            return;
        };
        if !matches_item(scene, id, query) {
            return;
        }
        let selected_inside = self
            .selected_items()
            .iter()
            .any(|item| item != id && scene.is_within(item, id));
        let expanded = !query.is_empty() || self.groups.expanded.contains(id) || selected_inside;
        entries.push(ObjectEntry {
            id: id.to_owned(),
            kind: EntryKind::Group { expanded, depth },
        });
        if expanded {
            // A group whose own name matches shows everything inside it.
            let query = if matches_entry(&group.name, &group.id, query) {
                ""
            } else {
                query
            };
            for member in &group.members {
                self.push_entry(scene, member, depth + 1, query, entries);
            }
        }
    }

    pub(super) fn group_row(&self, id: &str, expanded: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(group) = self.scene_revision().group(id) else {
            return div().into_any_element();
        };
        let active = self.tool == Some(Tool::Objects)
            && (self.selected.as_deref() == Some(id)
                || self.extra_selection.iter().any(|extra| extra == id));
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
        .on_click(cx.listener(move |view, event: &ClickEvent, window, cx| {
            view.show_tool(Tool::Objects);
            if event.modifiers().shift {
                view.toggle_selection(select.clone(), cx);
            } else {
                view.select_object(select.clone(), cx);
            }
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
        if !self.extra_selection.is_empty() {
            // Several selected items show the shared selection panel instead.
            return None;
        }
        let scene = self.scene_revision();
        let group = scene.group(id)?;
        let (center, size) = scene.group_bounds(id)?;
        let editable = !self.before
            && self.tool == Some(Tool::Objects)
            && self.project.review.working_text().is_some();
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
                "Group · {} members · {} objects · ID {}",
                group.members.len(),
                scene.group_objects(id).len(),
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
            .children(group.members.iter().map(|member| {
                let select = member.clone();
                sidebar_item(
                    SharedString::from(format!("group-member-{member}")),
                    self.object_title(member),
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
                .when_some(self.object_group_controls(cx), |pane, controls| {
                    pane.child(controls)
                })
            }
        };
        Some(pane.into_any_element())
    }

    /// The selected objects and groups, primary first.
    pub(super) fn selected_items(&self) -> Vec<String> {
        let scene = self.scene_revision();
        self.selected
            .iter()
            .chain(self.extra_selection.iter())
            .filter(|id| scene.object(id).is_some() || scene.group(id).is_some())
            .cloned()
            .collect()
    }

    /// Objects the viewport outlines besides the primary selected object:
    /// the other selected objects and every object in a selected group.
    pub(super) fn highlighted_objects(&self) -> Vec<String> {
        let scene = self.scene_revision();
        let mut outlined = Vec::new();
        for item in self.selected_items() {
            if scene.group(&item).is_some() {
                outlined.extend(scene.group_objects(&item).iter().map(|o| o.id.clone()));
            } else if self.selected.as_ref() != Some(&item) {
                outlined.push(item);
            }
        }
        outlined
    }

    /// Shift+click: add an object or group to the selection, or remove it.
    pub(super) fn toggle_selection(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(current) = self.selected.clone() else {
            return self.select_object(id, cx);
        };
        if current == id {
            match self.extra_selection.pop() {
                Some(next) => self.selected = Some(next),
                None => self.deselect_object(),
            }
        } else if let Some(index) = self.extra_selection.iter().position(|extra| *extra == id) {
            self.extra_selection.remove(index);
        } else {
            self.extra_selection.push(current);
            self.selected = Some(id);
        }
        self.clear_scene_draft();
        self.rename = None;
        self.reveal_selected_object();
        cx.notify();
    }

    /// Properties for several selected objects.
    pub(super) fn selection_details(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let objects = self.selected_items();
        if objects.len() < 2 {
            return None;
        }
        let pane = div()
            .flex()
            .flex_col()
            .gap(SPACE_1)
            .child(
                div()
                    .text_size(TYPE_CONTROL)
                    .child(format!("{} items selected", objects.len())),
            )
            .child(note("Shift+click adds or removes an object or group."))
            .children(objects.iter().map(|id| {
                let select = id.clone();
                sidebar_item(
                    SharedString::from(format!("selected-{id}")),
                    self.object_title(id),
                    false,
                )
                .on_click(cx.listener(move |view, _: &ClickEvent, _, cx| {
                    view.select_object(select.clone(), cx);
                }))
            }))
            .when_some(self.object_group_controls(cx), |pane, controls| {
                pane.child(controls)
            });
        Some(pane.into_any_element())
    }

    /// Group controls for the selected objects: join, leave or start a group.
    pub(super) fn object_group_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.before
            || self.tool != Some(Tool::Objects)
            || self.project.review.working_text().is_none()
        {
            return None;
        }
        let objects = self.selected_items();
        if objects.is_empty() {
            return None;
        }
        let scene = self.project.review.after();
        let several = objects.len() > 1;
        let only_groups = objects.iter().all(|id| scene.group(id).is_some());
        let pane = div().mt(SPACE_2).flex().flex_col().gap(SPACE_1).child(
            div()
                .font_weight(WEIGHT_HEADING)
                .text_size(TYPE_CONTROL)
                .child(if only_groups { "Parent group" } else { "Group" }),
        );
        let assign = |group: Option<String>| {
            let objects = objects.clone();
            cx.listener(move |view: &mut Self, _: &ClickEvent, _, cx| {
                view.queue_scene_edit(
                    SceneEdit::Group(GroupEdit::Assign {
                        members: objects.clone(),
                        group: group.clone(),
                    }),
                    cx,
                );
            })
        };
        let groups: Vec<_> = objects.iter().map(|id| scene.group_of(id)).collect();
        let shared = groups[0].filter(|first| {
            groups
                .iter()
                .all(|group| group.is_some_and(|group| group.id == first.id))
        });
        if let Some(group) = shared {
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
        let create = objects.clone();
        // A group cannot join itself or anything inside it.
        let targets: Vec<_> = scene
            .groups()
            .iter()
            .filter(|group| !objects.iter().any(|item| scene.is_within(&group.id, item)))
            .collect();
        let pane = pane
            .when(!several, |pane| {
                pane.child(note(
                    groups[0].map_or_else(|| "Not in a group".to_owned(), |g| g.name.clone()),
                ))
            })
            .child(
                action(
                    "new-group",
                    if several {
                        "Group Selected"
                    } else {
                        "New Group"
                    },
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.queue_scene_edit(
                        SceneEdit::Group(GroupEdit::Create {
                            members: create.clone(),
                        }),
                        cx,
                    );
                })),
            )
            .when(!targets.is_empty(), |pane| pane.child(note("Add to")))
            .children(targets.into_iter().map(|group| {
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

/// True when an object or group, or anything inside the group, matches the search.
fn matches_item(scene: &Scene, id: &str, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    if let Some(object) = scene.object(id) {
        return matches_entry(&object_label(object), &object.id, query);
    }
    scene.group(id).is_some_and(|group| {
        matches_entry(&group.name, &group.id, query)
            || group
                .members
                .iter()
                .any(|member| matches_item(scene, member, query))
    })
}

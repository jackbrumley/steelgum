//! The Objects list rows and which groups are open.
//!
//! Groups start folded. Selecting an item opens the groups around it once, so
//! the list shows it. The user can then fold any group, including one that
//! holds the selection, and it stays folded until the selection changes or
//! the user selects an item again. Fold state is kept per scene for the
//! session.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::{Context, prelude::*};
use steelgum::Scene;
use steelgum::review::SceneReview;

use super::super::object_rename::object_label;
use super::super::workspace::matches_entry;
use super::super::{ReviewWindow, Tool};
use crate::ui::sidebar_action;
use crate::ui::tokens::SPACE_1;

/// One row in the Objects list.
pub(in crate::editor) struct ObjectEntry {
    pub(in crate::editor) id: String,
    pub(in crate::editor) kind: EntryKind,
}

pub(in crate::editor) enum EntryKind {
    Group {
        expanded: bool,
        /// Folded around a selected item, so the row marks where it is.
        holds_selection: bool,
        depth: usize,
    },
    Object {
        depth: usize,
    },
}

/// Group fold state for each scene opened this session.
#[derive(Default)]
pub(in crate::editor) struct GroupFolds {
    scenes: HashMap<PathBuf, SceneFolds>,
}

#[derive(Default)]
struct SceneFolds {
    expanded: HashSet<String>,
    /// The selection whose groups were last opened.
    revealed: Vec<String>,
}

impl GroupFolds {
    pub(in crate::editor) fn is_expanded(&self, scene: &Path, group: &str) -> bool {
        self.scenes
            .get(scene)
            .is_some_and(|folds| folds.expanded.contains(group))
    }

    pub(in crate::editor) fn toggle(&mut self, scene: &Path, group: &str) {
        let expanded = &mut self.scene(scene).expanded;
        if !expanded.remove(group) {
            expanded.insert(group.to_owned());
        }
    }

    /// Open every group around the selected items. Unless `force` is set,
    /// this happens once per selection, so a group the user folded around
    /// the same selection stays folded.
    pub(in crate::editor) fn reveal(
        &mut self,
        key: &Path,
        scene: &Scene,
        selection: &[String],
        force: bool,
    ) {
        let folds = self.scene(key);
        if !force && folds.revealed == selection {
            return;
        }
        folds.revealed = selection.to_vec();
        for item in selection {
            let mut current = item.as_str();
            while let Some(parent) = scene.group_of(current) {
                folds.expanded.insert(parent.id.clone());
                current = &parent.id;
            }
        }
    }

    pub(in crate::editor) fn expand_all(&mut self, key: &Path, scene: &Scene) {
        self.scene(key)
            .expanded
            .extend(scene.groups().iter().map(|group| group.id.clone()));
    }

    /// Fold every group. The selection stays recorded as revealed, so it
    /// stays hidden until the user selects something.
    pub(in crate::editor) fn collapse_all(&mut self, key: &Path) {
        self.scene(key).expanded.clear();
    }

    fn scene(&mut self, key: &Path) -> &mut SceneFolds {
        self.scenes.entry(key.to_owned()).or_default()
    }
}

impl ReviewWindow {
    /// The Objects list rows in scene order. Each top-level group appears at
    /// its first object and lists its members, nested groups included, while
    /// expanded. A group also expands while a search matches inside it.
    pub(in crate::editor) fn object_entries(&self) -> Vec<ObjectEntry> {
        let scene = self.scene_revision();
        let key = self.fold_scene();
        let query = self.child_query(Tool::Objects);
        let mut entries = Vec::new();
        let mut listed = HashSet::new();
        for object in scene.objects() {
            let mut top = object.id.as_str();
            while let Some(parent) = scene.group_of(top) {
                top = &parent.id;
            }
            if listed.insert(top) {
                self.push_entry(scene, &key, top, 0, &query, &mut entries);
            }
        }
        entries
    }

    fn push_entry(
        &self,
        scene: &Scene,
        key: &Path,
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
        let expanded = !query.is_empty() || self.groups.folds.is_expanded(key, id);
        let holds_selection = !expanded
            && self
                .selected_items()
                .iter()
                .any(|item| item != id && scene.is_within(item, id));
        entries.push(ObjectEntry {
            id: id.to_owned(),
            kind: EntryKind::Group {
                expanded,
                holds_selection,
                depth,
            },
        });
        if expanded {
            // A group whose own name matches shows everything inside it.
            let query = if matches_entry(&group.name, &group.id, query) {
                ""
            } else {
                query
            };
            for member in group
                .members
                .iter()
                .filter_map(|uuid| scene.label_of(*uuid))
            {
                self.push_entry(scene, key, member, depth + 1, query, entries);
            }
        }
    }

    /// The scene the Objects list shows, as the key for its fold state. The
    /// built-in demo scene has no file, so its folds live under the empty path.
    pub(in crate::editor) fn fold_scene(&self) -> PathBuf {
        match &self.project.source {
            Some((repo, scene)) => repo.join(scene),
            None => PathBuf::new(),
        }
    }

    /// Open the groups around a changed selection and scroll to it.
    pub(in crate::editor) fn reveal_selected_object(&mut self) {
        self.reveal_selection(false);
    }

    /// Open the groups around the selection, even if the user folded them
    /// since it was last revealed, and scroll to it.
    pub(in crate::editor) fn reveal_selection(&mut self, force: bool) {
        let key = self.fold_scene();
        let selection = self.selected_items();
        let scene = revision(&self.project.review, self.before);
        self.groups.folds.reveal(&key, scene, &selection, force);
        if self.tool == Some(Tool::Objects)
            && let Some(id) = self.selected.as_deref()
            && let Some(index) = self
                .object_entries()
                .iter()
                .position(|entry| entry.id == id)
        {
            self.objects_scroll.scroll_to_item(index);
        }
    }

    /// Expand All and Collapse All, shown when the scene has groups.
    pub(in crate::editor) fn fold_controls(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if self.scene_revision().groups().is_empty() {
            return None;
        }
        let control = |id: &'static str, label: &'static str, expand: bool| {
            sidebar_action(id, label, false)
                .tab_stop(self.menu_open)
                .on_click(cx.listener(move |view, _, _, cx| {
                    let key = view.fold_scene();
                    if expand {
                        let scene = revision(&view.project.review, view.before);
                        view.groups.folds.expand_all(&key, scene);
                    } else {
                        view.groups.folds.collapse_all(&key);
                    }
                    cx.notify();
                }))
        };
        Some(
            gpui::div()
                .flex()
                .gap(SPACE_1)
                .child(control("expand-all-groups", "Expand All", true))
                .child(control("collapse-all-groups", "Collapse All", false))
                .into_any_element(),
        )
    }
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
                .filter_map(|uuid| scene.label_of(*uuid))
                .any(|member| matches_item(scene, member, query))
    })
}

/// The shown revision, borrowed apart from the rest of the window so the
/// fold state can change alongside it.
fn revision(review: &SceneReview, before: bool) -> &Scene {
    if before {
        review.before()
    } else {
        review.after()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A yard group holds a shed group, which holds a crate.
    fn scene() -> Scene {
        steelgum::scene_fixture::load(
            r#"{"version":2,"objects":[
  {"id":"crate","center":[0,0.5,0],"size":[1,1,1],"color":[1,2,3],"solid":true},
  {"id":"post","center":[3,0.5,0],"size":[1,1,1],"color":[1,2,3],"solid":true},
  {"id":"rock","center":[6,0.5,0],"size":[1,1,1],"color":[1,2,3],"solid":true}
],"groups":[
  {"id":"shed","name":"Shed","members":["crate"]},
  {"id":"yard","name":"Yard","members":["shed","post"]},
  {"id":"field","name":"Field","members":["rock"]}
]}"#,
        )
        .unwrap()
    }

    fn selection(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    const ROOM: &str = "room.json";

    #[test]
    fn groups_start_folded() {
        let folds = GroupFolds::default();
        assert!(!folds.is_expanded(Path::new(ROOM), "yard"));
    }

    #[test]
    fn selecting_reveals_every_enclosing_group() {
        let (scene, key) = (scene(), Path::new(ROOM));
        let mut folds = GroupFolds::default();
        folds.reveal(key, &scene, &selection(&["crate"]), false);
        assert!(folds.is_expanded(key, "shed"));
        assert!(folds.is_expanded(key, "yard"));
        assert!(!folds.is_expanded(key, "field"));
    }

    #[test]
    fn a_folded_group_around_the_selection_stays_folded() {
        let (scene, key) = (scene(), Path::new(ROOM));
        let mut folds = GroupFolds::default();
        let selected = selection(&["crate"]);
        folds.reveal(key, &scene, &selected, false);
        folds.toggle(key, "yard");
        // Redraws, tool switches and live refreshes reveal the same selection again.
        folds.reveal(key, &scene, &selected, false);
        assert!(!folds.is_expanded(key, "yard"));
        assert!(folds.is_expanded(key, "shed"));
    }

    #[test]
    fn selecting_another_item_or_selecting_again_reveals_it() {
        let (scene, key) = (scene(), Path::new(ROOM));
        let mut folds = GroupFolds::default();
        folds.reveal(key, &scene, &selection(&["crate"]), false);
        folds.collapse_all(key);
        folds.reveal(key, &scene, &selection(&["rock"]), false);
        assert!(folds.is_expanded(key, "field"));
        assert!(!folds.is_expanded(key, "yard"));
        folds.toggle(key, "field");
        folds.reveal(key, &scene, &selection(&["rock"]), true);
        assert!(folds.is_expanded(key, "field"));
    }

    #[test]
    fn collapse_all_keeps_the_selection_folded_away() {
        let (scene, key) = (scene(), Path::new(ROOM));
        let mut folds = GroupFolds::default();
        let selected = selection(&["crate"]);
        folds.reveal(key, &scene, &selected, false);
        folds.collapse_all(key);
        folds.reveal(key, &scene, &selected, false);
        assert!(!folds.is_expanded(key, "shed"));
        assert!(!folds.is_expanded(key, "yard"));
    }

    #[test]
    fn expand_all_opens_every_group() {
        let (scene, key) = (scene(), Path::new(ROOM));
        let mut folds = GroupFolds::default();
        folds.expand_all(key, &scene);
        for group in ["shed", "yard", "field"] {
            assert!(folds.is_expanded(key, group));
        }
    }

    #[test]
    fn each_scene_keeps_its_own_folds() {
        let scene = scene();
        let (room, hall) = (Path::new(ROOM), Path::new("hall.json"));
        let mut folds = GroupFolds::default();
        folds.expand_all(room, &scene);
        assert!(!folds.is_expanded(hall, "yard"));
        folds.toggle(hall, "field");
        assert!(folds.is_expanded(room, "yard"));
        assert!(folds.is_expanded(hall, "field"));
    }
}

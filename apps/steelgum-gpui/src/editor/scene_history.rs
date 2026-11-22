use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, KeyDownEvent, div, prelude::*};
use steelgum::project::{
    MANIFEST_FILE, ManifestEditReceipt, RestoredManifest, restore_project_manifest,
};
use steelgum::scene_edit::{SceneEditReceipt, restore_scene};

use crate::editor::live_refresh::{ProjectRefresh, SourceStamp};
use crate::editor::{ReviewWindow, Tool};
use crate::ui::{action, tokens::SPACE_1};

const HISTORY_LIMIT: usize = 32;

#[derive(Default)]
pub(super) struct EditHistory {
    files: HashMap<PathBuf, FileHistory>,
    sequence: u64,
}

#[derive(Default)]
struct FileHistory {
    undo: VecDeque<Entry>,
    redo: Vec<Entry>,
}

struct Entry {
    before: String,
    after: String,
    description: String,
    sequence: u64,
}

impl EditHistory {
    fn record(
        &mut self,
        file: &Path,
        related: Option<&Path>,
        before: String,
        after: String,
        description: String,
    ) {
        if before == after {
            return;
        }
        if let Some(related) = related
            && related != file
            && let Some(history) = self.files.get_mut(related)
        {
            history.redo.clear();
        }
        let history = self.files.entry(file.to_owned()).or_default();
        if history
            .undo
            .back()
            .is_some_and(|prior| prior.after != before)
        {
            history.undo.clear();
        }
        history.redo.clear();
        self.sequence += 1;
        history.undo.push_back(Entry {
            before,
            after,
            description,
            sequence: self.sequence,
        });
        if history.undo.len() > HISTORY_LIMIT {
            history.undo.pop_front();
        }
    }

    fn next<'a>(&'a self, scene: Option<&'a Path>, redo: bool) -> Option<(&'a Path, &'a Entry)> {
        let candidates = scene
            .into_iter()
            .chain([Path::new(MANIFEST_FILE)])
            .filter_map(|file| {
                let history = self.files.get(file)?;
                let entry = if redo {
                    history.redo.last()?
                } else {
                    history.undo.back()?
                };
                Some((file, entry))
            });
        // Undo walks both visible histories from newest to oldest. Redo reverses that order.
        if redo {
            candidates.min_by_key(|(_, entry)| entry.sequence)
        } else {
            candidates.max_by_key(|(_, entry)| entry.sequence)
        }
    }

    fn travelled(&mut self, file: &Path, redo: bool) {
        let Some(history) = self.files.get_mut(file) else {
            return;
        };
        if redo {
            if let Some(entry) = history.redo.pop() {
                history.undo.push_back(entry);
            }
        } else if let Some(entry) = history.undo.pop_back() {
            history.redo.push(entry);
        }
    }
}

enum Restored {
    Scene(Box<Result<ProjectRefresh, String>>),
    Manifest(Box<RestoredManifest>, Option<SourceStamp>, String),
}

impl ReviewWindow {
    pub(in crate::editor) fn record_scene_edit(
        &mut self,
        receipt: SceneEditReceipt,
        verb: &'static str,
    ) {
        if let Some(path) = self.history_scene().map(Path::to_owned) {
            self.definitions.authoring.history.record(
                &path,
                Some(Path::new(MANIFEST_FILE)),
                receipt.before,
                receipt.after,
                format!("{verb} {}", receipt.object_id),
            );
        }
    }

    pub(in crate::editor) fn record_manifest_edit(
        &mut self,
        receipt: ManifestEditReceipt,
        description: impl Into<String>,
    ) {
        self.project.manifest_text = Some(receipt.after.clone());
        let active_scene = self.history_scene().map(Path::to_owned);
        self.definitions.authoring.history.record(
            Path::new(MANIFEST_FILE),
            active_scene.as_deref(),
            receipt.before,
            receipt.after,
            description.into(),
        );
    }

    fn history_enabled(&self) -> bool {
        self.project.source.is_some()
            && !self.projects.closed
            && !self.loading
            && !self.definitions.writing
            && !self.projects.saving()
            && !self.pause_menu.saving()
            && self.definitions.authoring.draft.is_none()
            && self.rename.is_none()
            && self.pending_deletion.is_none()
            && !matches!(self.tool, Some(Tool::Starter | Tool::SceneDraft))
            && (self.tool != Some(Tool::Ui)
                || (self.definitions.screen_draft.is_none() && !self.pause_menu.editing()))
            && (self.tool != Some(Tool::Project) || self.projects.settings.is_none())
    }

    fn history_entry(&self, redo: bool) -> Option<(&Path, &Entry)> {
        self.definitions
            .authoring
            .history
            .next((!self.before).then(|| self.history_scene()).flatten(), redo)
    }

    pub(in crate::editor) fn scene_history_buttons(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.history_enabled()
            || (self.history_entry(false).is_none() && self.history_entry(true).is_none())
        {
            return None;
        }
        Some(
            div()
                .flex()
                .gap(SPACE_1)
                .children(
                    [
                        (false, "undo-scene", "Undo", "Ctrl+Z"),
                        (true, "redo-scene", "Redo", "Ctrl+Shift+Z or Ctrl+Y"),
                    ]
                    .into_iter()
                    .filter_map(|(redo, id, label, shortcut)| {
                        let (_, entry) = self.history_entry(redo)?;
                        let hint = format!("{label} {} · {shortcut}", entry.description);
                        Some(
                            action(id, label, false)
                                .aria_label(format!("{label} {}", entry.description))
                                .tooltip(crate::ui::text_tooltip(hint))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.travel_scene_history(redo, cx)
                                })),
                        )
                    }),
                )
                .into_any_element(),
        )
    }

    pub(in crate::editor) fn handle_scene_history_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let stroke = &event.keystroke;
        if !(stroke.modifiers.control || stroke.modifiers.platform) || stroke.modifiers.alt {
            return false;
        }
        let redo = match stroke.key.as_str() {
            "z" => stroke.modifiers.shift,
            "y" if !stroke.modifiers.shift => true,
            _ => return false,
        };
        if !self.history_enabled() || self.history_entry(redo).is_none() {
            return false;
        }
        self.travel_scene_history(redo, cx);
        true
    }

    fn travel_scene_history(&mut self, redo: bool, cx: &mut Context<Self>) {
        if !self.history_enabled() {
            return;
        }
        let Some((root, active_scene)) = self.project.source.clone() else {
            return;
        };
        let Some((file, entry)) = self.history_entry(redo) else {
            return;
        };
        let file = file.to_owned();
        let (expected, replacement) = if redo {
            (entry.before.clone(), entry.after.clone())
        } else {
            (entry.after.clone(), entry.before.clone())
        };
        let followed_start = self
            .project
            .manifest
            .as_ref()
            .is_some_and(|manifest| manifest.scene == active_scene);
        let edited_file = file.clone();
        self.definitions.writing = true;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    restore(&root, &edited_file, expected, replacement, followed_start)
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                view.definitions.writing = false;
                match result {
                    Ok(restored) => {
                        view.definitions.authoring.history.travelled(&file, redo);
                        view.refresh(cx);
                        match restored {
                            Restored::Scene(refreshed) => view.apply_refresh(*refreshed, cx),
                            Restored::Manifest(restored, stamp, text) => {
                                view.apply_restored_manifest(*restored, stamp, text, cx)
                            }
                        }
                    }
                    Err(error) => view.status = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_restored_manifest(
        &mut self,
        restored: RestoredManifest,
        stamp: Option<SourceStamp>,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let assets_changed = self
            .project
            .manifest
            .as_ref()
            .is_none_or(|manifest| manifest.assets != restored.manifest.assets);
        let scene_change = restored
            .starting_scene
            .zip(stamp)
            .map(|(review, stamp)| (restored.manifest.scene.clone(), review, stamp));
        self.project.name = restored.manifest.name.clone();
        self.project.manifest = Some(restored.manifest);
        self.project.manifest_text = Some(text);
        if let Some((scene, review, stamp)) = scene_change {
            self.switch_to_starting_scene(scene, review, stamp, cx);
        }
        if assets_changed {
            self.assets = Default::default();
            if self.expanded_tool == Some(Tool::Assets) {
                self.refresh_assets(cx);
            }
        }
        self.sync_project_settings();
        self.remember_project();
    }
}

fn restore(
    root: &Path,
    file: &Path,
    expected: String,
    replacement: String,
    followed_start: bool,
) -> Result<Restored, String> {
    if file == Path::new(MANIFEST_FILE) {
        let manifest_stamp = SourceStamp::read_manifest(root);
        let restored = restore_project_manifest(root, &expected, &replacement)
            .map_err(|error| error.to_string())?;
        let stamp = (followed_start && restored.starting_scene.is_some()).then(|| {
            SourceStamp::read_with_manifest(root, &restored.manifest.scene, manifest_stamp)
        });
        Ok(Restored::Manifest(Box::new(restored), stamp, replacement))
    } else {
        restore_scene(root, file, &expected, &replacement).map_err(|error| error.to_string())?;
        Ok(Restored::Scene(Box::new(ProjectRefresh::read(root, file))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_and_active_scene_undo_and_redo_in_order() {
        let manifest = Path::new(MANIFEST_FILE);
        let room = Path::new("room.json");
        let other = Path::new("other.json");
        let mut history = EditHistory::default();
        history.record(
            room,
            Some(manifest),
            "a".into(),
            "b".into(),
            "move crate".into(),
        );
        history.record(
            other,
            Some(manifest),
            "c".into(),
            "d".into(),
            "add light".into(),
        );
        history.record(
            manifest,
            Some(room),
            "e".into(),
            "f".into(),
            "rename project".into(),
        );

        assert_eq!(history.next(Some(room), false).unwrap().0, manifest);
        history.travelled(manifest, false);
        assert_eq!(history.next(Some(room), false).unwrap().0, room);
        history.travelled(room, false);
        assert_eq!(history.next(Some(room), true).unwrap().0, room);
        history.travelled(room, true);
        assert_eq!(history.next(Some(room), true).unwrap().0, manifest);
        assert_eq!(history.next(Some(other), false).unwrap().0, other);

        history.record(
            room,
            Some(manifest),
            "b".into(),
            "g".into(),
            "rename crate".into(),
        );
        assert!(history.next(Some(room), true).is_none());
        assert_eq!(
            history.next(Some(other), false).unwrap().1.description,
            "add light"
        );
    }
}

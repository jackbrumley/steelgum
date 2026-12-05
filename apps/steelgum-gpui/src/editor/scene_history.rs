use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use gpui::{AnyElement, Context, div, prelude::*};
use steelgum::project::{
    MANIFEST_FILE, ManifestEditReceipt, RestoredManifest, restore_project_manifest,
};
use steelgum::scene_edit::{SceneEditReceipt, restore_scene};

use crate::editor::live_refresh::{ProjectRefresh, SourceWatch};
use crate::editor::{ReviewWindow, Tool};
use crate::ui::{action, tokens::SPACE_1};
use steelgum_platform::error_chain::ErrorChain;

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
    /// Something other than this history wrote the file since its last
    /// entry, so the entries were dropped: applying one would overwrite it.
    overwritten: bool,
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
        history.overwritten = false;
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

    /// The window read `text` from `file`. Unless it is the text the next
    /// Undo or Redo expects, another writer changed the file, so drop the
    /// file's entries rather than let a step overwrite that change.
    fn reconcile(&mut self, file: &Path, text: &str) {
        let Some(history) = self.files.get_mut(file) else {
            return;
        };
        let expected = history
            .undo
            .back()
            .map(|entry| entry.after.as_str())
            .into_iter()
            .chain(history.redo.last().map(|entry| entry.before.as_str()));
        let mut expected = expected.peekable();
        if expected.peek().is_some() && expected.all(|known| known != text) {
            history.undo.clear();
            history.redo.clear();
            history.overwritten = true;
        }
    }

    fn overwritten(&self, file: &Path) -> bool {
        self.files
            .get(file)
            .is_some_and(|history| history.overwritten)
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
    Manifest(Box<RestoredManifest>, Option<SourceWatch>, String),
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

    /// Drop history the files read from disk no longer match. Called after
    /// the window reads the active scene and the manifest again.
    pub(in crate::editor) fn reconcile_history(&mut self) {
        let history = &mut self.definitions.authoring.history;
        if let Some(text) = self.project.manifest_text.as_deref() {
            history.reconcile(Path::new(MANIFEST_FILE), text);
        }
        if let (Some((_, scene)), Some(text)) = (
            self.project.source.as_ref(),
            self.project.review.working_text(),
        ) {
            history.reconcile(scene, text);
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
        if !self.history_step_available(false) && !self.history_step_available(true) {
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
                        if !self.history_step_available(redo) {
                            return None;
                        }
                        let (_, entry) = self.history_entry(redo)?;
                        let hint = format!("{label} {} · {shortcut}", entry.description);
                        Some(
                            action(id, label, false)
                                .aria_label(format!("{label} {}", entry.description))
                                .tooltip(crate::ui::text_tooltip(hint))
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.invoke_command(
                                        if redo { "history.redo" } else { "history.undo" },
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    }),
                )
                .into_any_element(),
        )
    }

    /// Whether Undo, or Redo with `redo`, has an entry it can apply now.
    pub(in crate::editor) fn history_step_available(&self, redo: bool) -> bool {
        self.history_step_refusal(redo).is_none()
    }

    /// Why Undo, or Redo with `redo`, cannot run now.
    pub(in crate::editor) fn history_step_refusal(&self, redo: bool) -> Option<&'static str> {
        if self.history_entry(redo).is_none() {
            let history = &self.definitions.authoring.history;
            let overwritten = (!self.before)
                .then(|| self.history_scene())
                .flatten()
                .into_iter()
                .chain([Path::new(MANIFEST_FILE)])
                .any(|file| history.overwritten(file));
            return Some(match (overwritten, redo) {
                (true, _) => {
                    "The file changed on disk after the last edit here, so its Undo history was cleared"
                }
                (false, true) => "There is no scene edit to redo",
                (false, false) => "There is no scene edit to undo",
            });
        }
        (!self.history_enabled()).then_some("Finish the open draft or the file being saved first")
    }

    pub(in crate::editor) fn travel_scene_history(&mut self, redo: bool, cx: &mut Context<Self>) {
        if !self.history_step_available(redo) {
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
                            Restored::Manifest(restored, watch, text) => {
                                view.apply_restored_manifest(*restored, watch, text, cx)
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
        watch: Option<SourceWatch>,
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
            .zip(watch)
            .map(|(review, watch)| (restored.manifest.scene.clone(), review, watch));
        self.project.name = restored.manifest.name.clone();
        self.project.manifest = Some(restored.manifest);
        self.project.manifest_text = Some(text);
        if let Some((scene, review, watch)) = scene_change {
            self.switch_to_starting_scene(scene, review, watch, cx);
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
        let watch = SourceWatch::start(root);
        let restored = restore_project_manifest(root, &expected, &replacement)
            .map_err(|error| ErrorChain(&error).to_string())?;
        let watch = (followed_start && restored.starting_scene.is_some())
            .then(|| watch.follow_scene(&restored.manifest.scene));
        Ok(Restored::Manifest(Box::new(restored), watch, replacement))
    } else {
        restore_scene(root, file, &expected, &replacement)
            .map_err(|error| ErrorChain(&error).to_string())?;
        Ok(Restored::Scene(Box::new(ProjectRefresh::read(root, file))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_writer_clears_the_files_history() {
        let room = Path::new("room.json");
        let mut history = EditHistory::default();
        history.record(room, None, "a".into(), "b".into(), "move crate".into());
        // The window reads back its own edit, then the text an Undo restores.
        history.reconcile(room, "b");
        assert!(history.next(Some(room), false).is_some());
        history.travelled(room, false);
        history.reconcile(room, "a");
        assert!(history.next(Some(room), true).is_some());
        // A rename written by an agent leaves text no step expects.
        history.reconcile(room, "renamed");
        assert!(history.next(Some(room), true).is_none());
        assert!(history.next(Some(room), false).is_none());
        assert!(history.overwritten(room));
        history.record(room, None, "renamed".into(), "c".into(), "move".into());
        assert!(!history.overwritten(room));
    }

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

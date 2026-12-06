use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{AnyElement, Context, Pixels, SharedString, div, prelude::*};
use steelgum::{Scene, project::resolve_project_path};

use super::{LoadedProject, ReviewWindow, Tool};
use crate::editor::workspace::matches_entry;
use crate::ui::tokens::ERROR;
use crate::ui::{
    sidebar_command, sidebar_create_row, sidebar_item, sidebar_list, sidebar_note,
    sidebar_scroll_list,
};
use steelgum_platform::error_chain::ErrorChain;

#[path = "scene_file_form.rs"]
mod form;

#[derive(Default)]
pub(super) struct SceneBrowser {
    entries: Vec<PathBuf>,
    scan_pending: bool,
    scanned: bool,
    issue: Option<String>,
    /// In a folder without steelgum.json, the first scene opened, which
    /// stands in as the starting scene a manifest would name.
    manifestless_start: Option<PathBuf>,
    file_draft: Option<form::SceneFileDraft>,
}

enum Destination {
    Browser,
    Changes,
    Object(String),
    Event(steelgum::telemetry::SceneEvent),
}

impl ReviewWindow {
    pub(super) fn starting_scene(&self) -> Option<&Path> {
        // A manifest names its starting scene by UUID. When no scene has it,
        // there is no starting scene; the editor's status says why.
        if self.project.manifest.is_some() {
            return self.project.targets.starting_scene();
        }
        self.scenes.manifestless_start.as_deref().or_else(|| {
            self.project
                .source
                .as_ref()
                .map(|(_, scene)| scene.as_path())
        })
    }

    pub(super) fn alternate_scene(&self) -> bool {
        self.project
            .source
            .as_ref()
            .is_some_and(|(_, current)| Some(current.as_path()) != self.starting_scene())
    }

    pub(super) fn is_scene_file(&self, path: &Path) -> bool {
        if self.scenes.entries.iter().any(|known| known == path)
            || self
                .project
                .source
                .as_ref()
                .is_some_and(|(_, current)| path == current)
            || Some(path) == self.starting_scene()
        {
            return true;
        }
        let folder = self
            .starting_scene()
            .and_then(Path::parent)
            .filter(|path| !path.as_os_str().is_empty());
        path.extension().is_some_and(|value| value == "json")
            && (path.starts_with("scenes") || folder.is_some_and(|parent| path.starts_with(parent)))
    }

    pub(super) fn refresh_scenes(&mut self, cx: &mut Context<Self>) {
        let Some(((root, current), start)) = self
            .project
            .source
            .clone()
            .zip(self.starting_scene().map(Path::to_owned))
        else {
            return;
        };
        if self.scenes.scan_pending {
            return;
        }
        self.scenes.scan_pending = true;
        self.scenes.issue = None;
        let scanned_root = root.clone();
        cx.spawn(async move |entity, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { discover_scenes(&scanned_root, &start, &current) })
                .await;
            let _ = entity.update(cx, |view, cx| {
                if view
                    .project
                    .source
                    .as_ref()
                    .is_none_or(|(path, _)| *path != root)
                {
                    return;
                }
                view.scenes.scan_pending = false;
                view.scenes.scanned = true;
                match result {
                    Ok(entries) => {
                        view.scenes.entries = entries;
                        if let Some((_, active)) = &view.project.source {
                            view.scenes.include(active.clone());
                        }
                    }
                    Err(error) => view.scenes.issue = Some(ErrorChain(error.as_ref()).to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn load_scenes_for_search(&mut self, cx: &mut Context<Self>) {
        if !self.scenes.scanned {
            self.refresh_scenes(cx);
        }
    }

    pub(super) fn scene_paths(&self) -> &[PathBuf] {
        &self.scenes.entries
    }

    pub(super) fn matching_scene(&self, query: &str) -> Option<PathBuf> {
        self.scenes
            .entries
            .iter()
            .find(|entry| scene_matches(entry, query))
            .cloned()
    }

    pub(super) fn scenes_navigation(&self, height: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let query = self.child_query(Tool::Scenes);
        let source = self.project.source.as_ref();
        sidebar_list()
            .when(source.is_some(), |pane| {
                pane.child(sidebar_create_row("new-scene-file", "New Scene").on_click(
                    cx.listener(|view, _, window, cx| view.begin_scene_file(false, window, cx)),
                ))
                .when(
                    !self.before && self.project.review.working_text().is_some(),
                    |pane| {
                        pane.child(
                            sidebar_command(
                                "duplicate-scene-file",
                                "Duplicate Current Scene",
                                false,
                            )
                            .on_click(cx.listener(
                                |view, _, window, cx| view.begin_scene_file(true, window, cx),
                            )),
                        )
                    },
                )
                .child(
                    sidebar_command("refresh-scenes", "Refresh Scenes", false)
                        .on_click(cx.listener(|view, _, _, cx| view.refresh_scenes(cx))),
                )
            })
            .when(self.scenes.scan_pending, |pane| {
                pane.child(sidebar_note("Finding scenes…"))
            })
            .when_some(self.scenes.issue.as_deref(), |pane, issue| {
                pane.child(sidebar_note(issue.to_owned()).text_color(ERROR))
            })
            .when(source.is_none(), |pane| {
                pane.child(sidebar_note("Open a project to browse its scenes."))
            })
            .child(
                sidebar_scroll_list("scene-library", height).children(
                    self.scenes
                        .entries
                        .iter()
                        .filter(|path| scene_matches(path, &query))
                        .map(|entry| {
                            let path = entry.clone();
                            let title = path
                                .file_stem()
                                .unwrap_or(path.as_os_str())
                                .to_string_lossy();
                            let starting = Some(path.as_path()) == self.starting_scene();
                            sidebar_item(
                                SharedString::from(format!("scene-file-{}", path.display())),
                                div().truncate().child(if starting {
                                    format!("{title} · Start")
                                } else {
                                    title.into_owned()
                                }),
                                source.is_some_and(|(_, active)| active == &path),
                            )
                            .tooltip(crate::ui::text_tooltip(path.display().to_string()))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.open_scene_from_browser(path.clone(), cx)
                                },
                            ))
                        }),
                ),
            )
            .into_any_element()
    }

    pub(super) fn open_scene_from_browser(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_scene(path, Destination::Browser, cx);
    }

    pub(super) fn open_scene_changes(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.open_scene(path, Destination::Changes, cx);
    }

    pub(super) fn open_scene_for_object(
        &mut self,
        path: PathBuf,
        object_id: String,
        cx: &mut Context<Self>,
    ) {
        self.open_scene(path, Destination::Object(object_id), cx);
    }

    /// Open the scene a scene exit leads to, at its arrival. The exit names
    /// both by UUID, so the destination file is read to find them.
    pub(super) fn open_exit_destination(
        &mut self,
        scene: steelgum::Uuid,
        arrival: steelgum::Uuid,
        cx: &mut Context<Self>,
    ) {
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        let found = steelgum::scene_links::SceneDirectory::load(&root).and_then(|scenes| {
            let path = scenes.resolve(scene)?.to_owned();
            let file = steelgum::scene_links::read_scene(&root, &path)?;
            let label = steelgum::scene_links::arrival(&file.scene, arrival)?
                .id
                .clone();
            Ok((path, label))
        });
        match found {
            Ok((path, label)) => self.open_scene_for_object(path, label, cx),
            Err(error) => {
                self.status = Some(format!(
                    "Cannot open the exit's destination: {}",
                    ErrorChain(&error)
                ));
                cx.notify();
            }
        }
    }

    pub(super) fn inspect_scene_event(
        &mut self,
        event: &steelgum::telemetry::SceneEvent,
        cx: &mut Context<Self>,
    ) {
        if event.is_valid() {
            self.open_scene(event.scene.clone(), Destination::Event(event.clone()), cx);
        }
    }

    /// Open a scene by its project-relative path, as `scene.open` does,
    /// reporting why it cannot instead of only showing a notice.
    pub(super) fn open_scene_by_path(&mut self, path: &str, cx: &mut Context<Self>) -> Result<()> {
        let path = PathBuf::from(path);
        if let Some(refusal) = self.scene_switch_refusal(false) {
            bail!("{refusal}");
        }
        ensure!(
            self.is_scene_file(&path),
            "{} is not a scene of this project. Scenes: {}",
            path.display(),
            self.scenes
                .entries
                .iter()
                .map(|scene| scene.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        self.open_scene_from_browser(path, cx);
        Ok(())
    }

    /// Why the window cannot switch scenes now. Inspecting a playtest's
    /// scene event may switch while the playtest runs.
    fn scene_switch_refusal(&self, inspecting: bool) -> Option<&'static str> {
        (self.project_edit_busy()
            || (!inspecting && self.run_state.busy())
            || self.has_project_draft())
        .then_some("Finish the current operation or draft before switching scenes.")
    }

    fn open_scene(&mut self, path: PathBuf, destination: Destination, cx: &mut Context<Self>) {
        let Some((root, current)) = self.project.source.clone() else {
            return;
        };
        let inspecting = matches!(destination, Destination::Event(_));
        if let Some(refusal) = self.scene_switch_refusal(inspecting) {
            self.status = Some(refusal.into());
            cx.notify();
            return;
        }
        if path == current {
            self.reveal_scene_destination(&path, destination, cx);
            return;
        }
        self.loading = true;
        self.status = None;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    resolve_project_path(&root, &path)?;
                    LoadedProject::read(root, Some(path))
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                view.loading = false;
                match loaded {
                    Ok(loaded) => {
                        let path = loaded.path.clone();
                        if view.project.manifest.is_none()
                            && view.scenes.manifestless_start.is_none()
                        {
                            view.scenes.manifestless_start = Some(current);
                        }
                        view.project = loaded.into_project();
                        view.reset_scene_view();
                        view.watch_project(cx);
                        view.remember_project();
                        view.reveal_scene_destination(&path, destination, cx);
                        view.apply_scene_start_camera();
                    }
                    Err(error) => {
                        view.status = Some(format!(
                            "Could not open scene: {}",
                            ErrorChain(error.as_ref())
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn reset_scene_view(&mut self) {
        self.before = false;
        self.references = None;
        self.deselect_object();
        self.clear_scene_draft();
        self.pending_deletion = None;
        self.focus = false;
        self.viewport.reset_pan();
        self.close_properties();
    }

    fn reveal_scene_destination(
        &mut self,
        path: &Path,
        destination: Destination,
        cx: &mut Context<Self>,
    ) {
        match destination {
            Destination::Browser => {
                self.scenes.include(path.to_owned());
                self.expand_tool(Some(Tool::Scenes));
                // A project opened since the last scan lists only the scene
                // it shows until the Scenes list is read.
                self.load_scenes_for_search(cx);
            }
            Destination::Changes => self.select_changed_file(path.to_owned(), cx),
            Destination::Event(mut event) => {
                use sha2::{Digest, Sha256};
                self.before = false;
                self.focus = false;
                self.viewport.reset_pan();
                // The UUID finds the object after a rename; the label is
                // the fallback for events from runners that send none.
                let renamed = event
                    .object_uuid
                    .and_then(|uuid| self.project.review.after().label_of(uuid))
                    .map(str::to_owned);
                if let Some(id) = renamed.as_ref().or(event.object.as_ref()) {
                    if self.project.review.after().object(id).is_some() {
                        self.tool = Some(Tool::Objects);
                        self.closing_pane = None;
                        self.select_object(id.clone(), cx);
                    } else {
                        self.deselect_object();
                        self.status = Some(format!(
                            "The event's object {id} is absent from the current scene."
                        ));
                    }
                } else {
                    self.deselect_object();
                }
                if event.scene_sha256.as_ref().is_some_and(|hash| {
                    self.project.review.working_text().is_none_or(|text| {
                        format!("{:x}", Sha256::digest(text.as_bytes())) != *hash
                    })
                }) {
                    self.status = Some("This event came from a different scene revision.".into());
                    event.position = None;
                }
                self.scene_event_marker = Some(event);
            }
            Destination::Object(id) => {
                if self.project.review.after().object(&id).is_some() {
                    self.before = false;
                    self.show_tool(Tool::Objects);
                    self.select_object(id, cx);
                } else {
                    self.status = Some(format!("No object {id} in {}.", path.display()));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn history_scene(&self) -> Option<&Path> {
        self.project.source.as_ref().map(|(_, path)| path.as_path())
    }
}

impl SceneBrowser {
    fn include(&mut self, path: PathBuf) {
        if let Err(index) = self.entries.binary_search(&path) {
            self.entries.insert(index, path);
        }
    }
}

fn scene_matches(path: &Path, query: &str) -> bool {
    matches_entry(&path.to_string_lossy(), "", query)
}

/// List the start and current scenes plus valid scene files in the project's scene folders.
pub(crate) fn discover_scenes(root: &Path, start: &Path, current: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = vec![start.to_owned(), current.to_owned()];
    let mut folders = vec![PathBuf::from("scenes")];
    if let Some(folder) = start
        .parent()
        .filter(|folder| !folder.starts_with("scenes"))
    {
        folders.push(folder.to_owned());
    }
    while let Some(folder) = folders.pop() {
        let absolute = root.join(&folder);
        let metadata = match absolute.symlink_metadata() {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(error)
                    .with_context(|| format!("Could not read {}", absolute.display()));
            }
        };
        if !metadata.is_dir() || !absolute.canonicalize()?.starts_with(root) {
            continue;
        }
        for entry in absolute
            .read_dir()
            .with_context(|| format!("Could not list {}", absolute.display()))?
        {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = folder.join(entry.file_name());
            if kind.is_dir() && !folder.as_os_str().is_empty() {
                folders.push(path);
            } else if kind.is_file()
                && path.extension().is_some_and(|value| value == "json")
                && std::fs::read_to_string(entry.path())
                    .is_ok_and(|text| Scene::from_json(&text).is_ok())
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn inspection_keeps_the_timeline_open_and_marks_only_the_matching_revision() {
        use gpui::{AppContext, HeadlessAppContext};
        use std::sync::Arc;
        use steelgum::telemetry::SceneEvent;

        let scene = PathBuf::from("room.json");
        let mut project = crate::editor::Project::demo(crate::demo().unwrap());
        project.source = Some((PathBuf::from("."), scene.clone()));
        let mut app =
            HeadlessAppContext::new(Arc::new(gpui_wgpu::CosmicTextSystem::new("sans-serif")));
        let entity = app.new(|cx| ReviewWindow::new(project, cx));
        app.update(|cx| {
            entity.update(cx, |view, cx| {
                view.show_tool(Tool::Build);
                let mut event = SceneEvent {
                    tick: 9,
                    scene,
                    kind: "trigger-activated".into(),
                    label: "Trigger activated".into(),
                    object: Some("plate".into()),
                    object_uuid: None,
                    position: Some([0., 0.1, 1.]),
                    scene_sha256: None,
                };
                view.inspect_scene_event(&event, cx);
                assert!(view.expanded_tool == Some(Tool::Build));
                assert_eq!(view.selected.as_deref(), Some("plate"));
                assert_eq!(view.viewport_view().event_position, event.position);
                event.scene_sha256 = Some("a".repeat(64));
                view.inspect_scene_event(&event, cx);
                assert!(view.viewport_view().event_position.is_none());
                assert!(
                    view.status
                        .as_deref()
                        .unwrap()
                        .contains("different scene revision")
                );
            })
        });
    }

    #[test]
    fn scene_library_finds_nested_scenes_and_skips_unrelated_json() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path().canonicalize()?;
        std::fs::create_dir_all(root.join("scenes/bonus"))?;
        std::fs::write(
            root.join("scenes/first.json"),
            steelgum::scene_fixture::upgrade(r#"{"version":1,"objects":[]}"#, "scenes/first.json"),
        )?;
        std::fs::write(
            root.join("scenes/bonus/second.json"),
            steelgum::scene_fixture::upgrade(
                r#"{"version":1,"objects":[]}"#,
                "scenes/bonus/second.json",
            ),
        )?;
        std::fs::write(
            root.join("scenes/metadata.json"),
            r#"{"version":1,"label":"Not a scene"}"#,
        )?;
        let start = Path::new("scenes/first.json");
        assert_eq!(
            discover_scenes(&root, start, start)?,
            [PathBuf::from("scenes/bonus/second.json"), start.to_owned()]
        );
        Ok(())
    }
}

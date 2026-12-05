use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{AnyElement, Context, SharedString, Task, div, prelude::*};
use steelgum::project::{MANIFEST_FILE, ProjectManifest};

use super::super::{ReviewWindow, Tool};
use crate::editor::workspace::matches_entry;
use crate::ui::tokens::{ERROR, SPACE_2};
use crate::ui::{
    action, note, sidebar_children, sidebar_group, sidebar_item, sidebar_list, sidebar_note,
    sidebar_row, sidebar_subsection,
};
use steelgum_platform::error_chain::ErrorChain;

#[path = "project_diff.rs"]
mod diff;
#[path = "project_changes_git.rs"]
mod repository;
use repository::{ChangedFile, file_diff, snapshot};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum ChangedFileGroup {
    Scene,
    ProjectAndUi,
    Assets,
    CodeAndProjectFiles,
}

impl ChangedFileGroup {
    const ALL: [Self; 4] = [
        Self::Scene,
        Self::ProjectAndUi,
        Self::Assets,
        Self::CodeAndProjectFiles,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Scene => "Scene",
            Self::ProjectAndUi => "Project and UI",
            Self::Assets => "Assets",
            Self::CodeAndProjectFiles => "Code and project files",
        }
    }
}

#[derive(Default)]
pub(super) struct ProjectChanges {
    files: Vec<ChangedFile>,
    collapsed_groups: HashSet<ChangedFileGroup>,
    original: Option<ProjectManifest>,
    selection: Option<PathBuf>,
    diff: Option<Result<String, String>>,
    diff_no_wrap: bool,
    preview_generation: u64,
    issue: Option<String>,
    watcher: Option<Task<()>>,
}

impl ProjectChanges {
    fn group_expanded(&self, group: ChangedFileGroup) -> bool {
        !self.collapsed_groups.contains(&group)
    }

    fn toggle_group(&mut self, group: ChangedFileGroup) {
        if !self.collapsed_groups.remove(&group) {
            self.collapsed_groups.insert(group);
        }
    }
}

impl ReviewWindow {
    pub(in crate::editor) fn watch_project_changes(&mut self, cx: &mut Context<Self>) {
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        if self.definitions.changes.watcher.is_some() {
            return;
        }

        self.definitions.changes.watcher = Some(cx.spawn(async move |entity, cx| {
            loop {
                let path = root.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { snapshot(&path) })
                    .await;
                let keep_watching = entity
                    .update(cx, |view, cx| {
                        if view
                            .project
                            .source
                            .as_ref()
                            .is_none_or(|(current, _)| *current != root)
                        {
                            return false;
                        }
                        let changes = &mut view.definitions.changes;
                        match result {
                            Ok((files, original)) => {
                                if changes.selection.as_ref().is_some_and(|selected| {
                                    !files.iter().any(|file| &file.path == selected)
                                }) {
                                    changes.selection = None;
                                }
                                changes.files = files;
                                changes.original = original;
                                changes.issue = None;
                            }
                            Err(error) => {
                                changes.issue = Some(ErrorChain(error.as_ref()).to_string());
                            }
                        }
                        let visible = view.expanded_tool == Some(Tool::Changes)
                            || !view.search.trim().is_empty();
                        if !visible {
                            changes.watcher = None;
                        }
                        cx.notify();
                        visible
                    })
                    .unwrap_or(false);
                if !keep_watching {
                    break;
                }
                cx.background_executor().timer(Duration::from_secs(3)).await;
            }
        }));
    }

    fn changed_file_group(&self, path: &Path) -> ChangedFileGroup {
        let assets = self
            .project
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.assets.as_deref())
            .unwrap_or_else(|| Path::new("assets"));
        if path == Path::new(MANIFEST_FILE) {
            ChangedFileGroup::ProjectAndUi
        } else if path.starts_with(assets) {
            ChangedFileGroup::Assets
        } else if self.is_scene_file(path) {
            ChangedFileGroup::Scene
        } else {
            ChangedFileGroup::CodeAndProjectFiles
        }
    }

    pub(in crate::editor) fn matching_changed_file(&self, query: &str) -> Option<PathBuf> {
        self.definitions
            .changes
            .files
            .iter()
            .find(|file| {
                matches_entry(
                    &file.path.to_string_lossy(),
                    self.changed_file_group(&file.path).label(),
                    query,
                )
            })
            .map(|file| file.path.clone())
    }

    pub(in crate::editor) fn changed_file_count(&self) -> usize {
        self.definitions.changes.files.len()
    }

    pub(in crate::editor) fn select_changed_file(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let group = self.changed_file_group(&path);
        self.deselect_object();
        self.show_tool(Tool::Changes);
        self.definitions.changes.collapsed_groups.remove(&group);
        self.definitions.changes.selection = Some(path);
        self.refresh_file_diff(cx);
        cx.notify();
    }

    fn refresh_file_diff(&mut self, cx: &mut Context<Self>) {
        let changes = &mut self.definitions.changes;
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        let Some(row) = changes
            .files
            .iter()
            .find(|file| Some(&file.path) == changes.selection.as_ref())
        else {
            return;
        };
        let previous = row.source.clone();
        let path = row.path.clone();
        changes.diff = None;
        changes.preview_generation = changes.preview_generation.wrapping_add(1);
        let generation = changes.preview_generation;
        if row.status == *b"??" {
            return;
        }
        cx.spawn(async move |entity, cx| {
            let request = (root.clone(), path.clone());
            let result = cx
                .background_executor()
                .spawn(async move {
                    file_diff(&root, &path, previous.as_deref())
                        .map_err(|error| ErrorChain(error.as_ref()).to_string())
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                let changes = &mut view.definitions.changes;
                if changes.preview_generation == generation
                    && changes.selection.as_ref() == Some(&request.1)
                    && view
                        .project
                        .source
                        .as_ref()
                        .is_some_and(|(root, _)| *root == request.0)
                {
                    changes.diff = Some(result);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::editor) fn clear_changed_file(&mut self) {
        self.definitions.changes.selection = None;
        self.definitions.changes.diff = None;
    }

    pub(in crate::editor) fn changed_files(
        &self,
        query: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let changes = &self.definitions.changes;
        sidebar_list()
            .when_some(changes.issue.as_deref(), |panel, error| {
                panel.child(sidebar_note(error.to_owned()).text_color(ERROR))
            })
            .when(
                self.project.source.is_some()
                    && changes.files.is_empty()
                    && changes.issue.is_none(),
                |panel| panel.child(sidebar_note("No changed files.")),
            )
            .children(ChangedFileGroup::ALL.into_iter().filter_map(|group| {
                let files = changes.files.iter().filter(|file| {
                    self.changed_file_group(&file.path) == group
                        && matches_entry(&file.path.to_string_lossy(), group.label(), query)
                });
                files.clone().next()?;
                let expanded = changes.group_expanded(group);
                Some(
                    sidebar_group(false)
                        .child(
                            sidebar_subsection(
                                ("changed-file-group", group as usize),
                                group.label(),
                                expanded,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.definitions.changes.toggle_group(group);
                                    cx.notify();
                                },
                            )),
                        )
                        .when(expanded, |section| {
                            section.child(sidebar_children().children(files.map(|file| {
                                let path = file.path.clone();
                                let title = path.display().to_string();
                                sidebar_item(
                                    SharedString::from(format!("changed-file-{title}")),
                                    div().truncate().child(title.clone()),
                                    Some(&path) == changes.selection.as_ref(),
                                )
                                .tooltip(crate::ui::text_tooltip(format!(
                                    "{title} · {}",
                                    file.label()
                                )))
                                .on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.select_changed_file(path.clone(), cx)
                                    },
                                ))
                            })))
                        }),
                )
            }))
            .into_any_element()
    }

    pub(in crate::editor) fn changed_file_properties(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let changes = &self.definitions.changes;
        let file = changes
            .files
            .iter()
            .find(|file| Some(&file.path) == changes.selection.as_ref())?;
        let can_open = !file.status.contains(&b'D');
        let path = file.path.clone();
        let is_scene = self
            .project
            .source
            .as_ref()
            .is_some_and(|(_, scene)| *scene == path);
        let other_scene =
            (!is_scene && can_open && self.is_scene_file(&path)).then(|| path.clone());
        let is_manifest = path == Path::new(MANIFEST_FILE);
        Some(
            div()
                .flex()
                .flex_col()
                .gap(SPACE_2)
                .child(note(file.path.display().to_string()))
                .child(note(file.label()))
                .when_some(file.source.as_ref(), |panel, source| {
                    panel.child(note(format!("Previous path · {}", source.display())))
                })
                .when(can_open, |panel| {
                    panel.child(
                        action("open-changed-definition", "Open File", false).on_click(
                            cx.listener(move |view, _, _, cx| view.open_project_file(&path, cx)),
                        ),
                    )
                })
                .when_some(other_scene, |panel, scene| {
                    panel.child(
                        action("open-scene-changes", "Review Scene Objects", false).on_click(
                            cx.listener(move |view, _, _, cx| {
                                view.open_scene_changes(scene.clone(), cx)
                            }),
                        ),
                    )
                })
                .when(is_scene, |panel| {
                    panel.child(note("Changed objects")).children(
                        self.project.review.changes().iter().map(|change| {
                            let id = change.id.clone();
                            sidebar_row(
                                SharedString::from(format!("changed-scene-object-{id}")),
                                self.object_title(&id),
                                false,
                            )
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.select_object(id.clone(), cx);
                                },
                            ))
                        }),
                    )
                })
                .when(is_manifest, |panel| {
                    panel.children(self.changed_screens(cx))
                })
                .when(file.status != *b"??", |panel| {
                    panel.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(SPACE_2)
                            .child(action("refresh-file-diff", "Refresh Diff", false).on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.refresh_file_diff(cx);
                                    cx.notify();
                                }),
                            ))
                            .child(
                                action("wrap-file-diff", "Wrap Lines", !changes.diff_no_wrap)
                                    .aria_toggled(if changes.diff_no_wrap {
                                        gpui::accesskit::Toggled::False
                                    } else {
                                        gpui::accesskit::Toggled::True
                                    })
                                    .on_click(cx.listener(|view, _, _, cx| {
                                        view.definitions.changes.diff_no_wrap =
                                            !view.definitions.changes.diff_no_wrap;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
                .when_some(changes.diff.as_ref(), |panel, diff| match diff {
                    Ok(text) if text.is_empty() => panel.child(note("No combined text diff.")),
                    Ok(text) => panel.child(diff::code_diff(text, !changes.diff_no_wrap)),
                    Err(error) => panel.child(note(error.clone()).text_color(ERROR)),
                })
                .into_any_element(),
        )
    }

    fn changed_screens(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current = self.project.manifest.as_ref();
        let original = self.definitions.changes.original.as_ref();
        let mut rows = Vec::new();
        for (id, title) in self.screen_choices() {
            let changed = if id == "pause-menu" {
                current.and_then(|m| m.pause_menu.as_ref())
                    != original.and_then(|m| m.pause_menu.as_ref())
            } else {
                let find = |manifest: Option<&ProjectManifest>| {
                    manifest.and_then(|m| m.screens.iter().find(|screen| screen.id == id).cloned())
                };
                find(current) != find(original)
            };
            if !changed {
                continue;
            }
            let id = id.to_owned();
            rows.push(
                sidebar_row(
                    SharedString::from(format!("changed-screen-{id}")),
                    title.to_owned(),
                    false,
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.select_screen(id.clone());
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        if let Some(original) = original {
            rows.extend(
                original
                    .screens
                    .iter()
                    .filter(|screen| {
                        current.is_none_or(|m| !m.screens.iter().any(|item| item.id == screen.id))
                    })
                    .map(|screen| note(format!("{} removed", screen.title)).into_any_element()),
            );
            if original.pause_menu.is_some() && current.is_none_or(|m| m.pause_menu.is_none()) {
                rows.push(note("Pause Menu removed").into_any_element());
            }
        }
        rows
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::Arc;

    use gpui::{AppContext, HeadlessAppContext};
    use gpui_wgpu::CosmicTextSystem;

    use super::*;
    use crate::editor::Project;

    #[test]
    fn file_groups_fold_independently_and_selecting_a_file_reveals_its_group() {
        let project = Project::demo(crate::demo().unwrap());
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let view = app.new(|cx| ReviewWindow::new(project, cx));
        app.update(|cx| {
            view.update(cx, |view, cx| {
                let scene = ChangedFileGroup::Scene;
                let assets = ChangedFileGroup::Assets;
                let changes = &mut view.definitions.changes;
                assert!(
                    ChangedFileGroup::ALL
                        .into_iter()
                        .all(|group| changes.group_expanded(group))
                );

                changes.toggle_group(scene);
                changes.toggle_group(assets);
                assert!(!changes.group_expanded(scene));
                assert!(!changes.group_expanded(assets));
                assert!(changes.group_expanded(ChangedFileGroup::ProjectAndUi));

                view.select_changed_file(PathBuf::from("assets/box.png"), cx);
                let changes = &view.definitions.changes;
                assert!(!changes.group_expanded(scene));
                assert!(changes.group_expanded(assets));
            });
        });
    }
}

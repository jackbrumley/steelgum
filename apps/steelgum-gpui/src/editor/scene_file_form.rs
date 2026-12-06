use std::path::PathBuf;

use gpui::{AnyElement, Context, FocusHandle, KeyDownEvent, Window, div, prelude::*};
use steelgum::scene_create::{SceneSeed, create_scene, scene_path};

use super::super::{ReviewWindow, Tool};
use crate::ui::tokens::{ERROR, SPACE_2};
use crate::ui::{LineInput, action, note, primary_button};
use steelgum_platform::error_chain::ErrorChain;

pub(super) struct SceneFileDraft {
    name: LineInput,
    focus: FocusHandle,
    source: Option<(PathBuf, String)>,
    issue: Option<String>,
}

impl ReviewWindow {
    pub(in crate::editor) fn clear_scene_file_draft(&mut self) {
        self.scenes.file_draft = None;
    }

    pub(in crate::editor) fn has_scene_file_draft(&self) -> bool {
        self.scenes
            .file_draft
            .as_ref()
            .is_some_and(|draft| !draft.name.text().trim().is_empty())
    }

    pub(super) fn begin_scene_file(
        &mut self,
        duplicate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project_busy() || (self.tool != Some(Tool::SceneDraft) && self.has_project_draft())
        {
            self.status =
                Some("Finish the current operation or draft before creating a scene.".into());
            cx.notify();
            return;
        }
        let Some((_, path)) = &self.project.source else {
            return;
        };
        let (name, source) = if duplicate {
            let Some(expected) = self.project.review.working_text().filter(|_| !self.before) else {
                return;
            };
            let name = path
                .file_stem()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .replace(['-', '_'], " ");
            (
                format!("{name} copy"),
                Some((path.clone(), expected.to_owned())),
            )
        } else {
            (String::new(), None)
        };
        self.show_tool(Tool::SceneDraft);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        self.scenes.file_draft = Some(SceneFileDraft {
            name: LineInput::new(name),
            focus,
            source,
            issue: None,
        });
        cx.notify();
    }

    pub(in crate::editor) fn scene_file_panel(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(draft) = &self.scenes.file_draft else {
            return div().into_any_element();
        };
        let path = scene_path(draft.name.text());
        let label = if draft.source.is_some() {
            "Duplicate Scene"
        } else {
            "Create Scene"
        };
        let active = self.tool == Some(Tool::SceneDraft) && !self.loading;
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .child(note("Scene name"))
            .child(draft.name.element(
                ("scene-file-name", "Scene name"),
                &draft.focus,
                active,
                window,
                cx,
                |view| view.scenes.file_draft.as_mut().map(|draft| &mut draft.name),
            ))
            .when_some(path.as_ref().ok(), |pane, file| {
                pane.child(note(file.display().to_string()))
            })
            .when_some(draft.source.as_ref(), |pane, (source, _)| {
                pane.child(note(format!("Copy of {}", source.display())))
            })
            .when_some(draft.issue.as_ref(), |pane, issue| {
                pane.child(note(issue.clone()).text_color(ERROR))
            })
            .when(self.loading, |pane| pane.child(note("Saving scene…")))
            .when(active && path.is_ok(), |pane| {
                pane.child(
                    primary_button("save-scene-file", label)
                        .on_click(cx.listener(|view, _, _, cx| view.save_scene_file(cx))),
                )
            })
            .when(active, |pane| {
                pane.child(
                    action("cancel-scene-file", "Cancel", false).on_click(cx.listener(
                        |view, _, window, cx| {
                            view.close_properties();
                            view.workspace_focus.focus(window, cx);
                            cx.notify();
                        },
                    )),
                )
            })
            .into_any_element()
    }

    pub(in crate::editor) fn handle_scene_file_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.tool != Some(Tool::SceneDraft) || self.loading {
            return false;
        }
        let Some(draft) = self.scenes.file_draft.as_mut() else {
            return false;
        };
        if !draft.focus.is_focused(window) {
            return false;
        }
        match event.keystroke.key.as_str() {
            "enter" => self.save_scene_file(cx),
            "escape" => {
                self.close_properties();
                self.workspace_focus.focus(window, cx);
            }
            _ if draft.name.handle_key(&event.keystroke, cx) => draft.issue = None,
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn save_scene_file(&mut self, cx: &mut Context<Self>) {
        if self.project_busy() {
            return;
        }
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        let Some(draft) = self.scenes.file_draft.as_mut() else {
            return;
        };
        let name = draft.name.text().to_owned();
        if let Err(error) = scene_path(&name) {
            draft.issue = Some(ErrorChain(&error).to_string());
            cx.notify();
            return;
        }
        let source = draft.source.clone();
        draft.issue = None;
        self.loading = true;
        cx.notify();
        cx.spawn(async move |entity, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let seed = source
                        .as_ref()
                        .map_or(SceneSeed::New, |(source, expected)| SceneSeed::Duplicate {
                            source,
                            expected,
                        });
                    create_scene(&root, &name, seed)
                })
                .await;
            let _ = entity.update(cx, |view, cx| {
                view.loading = false;
                match result {
                    Ok(path) => {
                        view.scenes.file_draft = None;
                        view.scenes.include(path.clone());
                        if view.tool == Some(Tool::SceneDraft) {
                            view.close_properties();
                        }
                        view.open_scene_from_browser(path, cx);
                    }
                    Err(error) => {
                        if let Some(draft) = &mut view.scenes.file_draft {
                            draft.issue = Some(ErrorChain(&error).to_string());
                        } else {
                            view.status = Some(ErrorChain(&error).to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::path::Path;
    use std::process::Command;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui::{
        AppContext, HeadlessAppContext, Keystroke, WindowHandle, current_headless_renderer, px,
        size,
    };
    use gpui_wgpu::CosmicTextSystem;

    use super::*;
    use crate::editor::Project;

    #[test]
    #[ignore = "requires an available Vulkan adapter"]
    fn scene_form_duplicates_and_creates_scenes_then_opens_them() -> anyhow::Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let original = PathBuf::from("scenes/first-room.json");
        std::fs::create_dir(root.join("scenes"))?;
        let text = crate::demo()?.after().to_json()?;
        std::fs::write(root.join(&original), &text)?;
        for arguments in [
            &["init", "-q"][..],
            &["add", "scenes/first-room.json"],
            &["commit", "-qm", "First room"],
        ] {
            let status = Command::new("git")
                .current_dir(root)
                .args([
                    "-c",
                    "user.name=Steelgum test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(arguments)
                .status()?;
            anyhow::ensure!(status.success(), "Could not prepare the scene form fixture");
        }

        let project = Project::open(root.to_owned(), original.clone())?;
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(CosmicTextSystem::new("sans-serif")),
            Arc::new(()),
            current_headless_renderer,
        );
        let window = app.open_window(size(px(1024.), px(680.)), |window, cx| {
            cx.new(|cx| {
                let mut view = ReviewWindow::new(project, cx);
                view.begin_scene_file(true, window, cx);
                view
            })
        })?;
        let _ = app.capture_screenshot(window.into())?;
        key(&mut app, window, "enter")?;
        let duplicate = Path::new("scenes/first-room-copy.json");
        wait_for_scene(&mut app, window, duplicate)?;
        assert_eq!(std::fs::read_to_string(root.join(duplicate))?, text);
        assert_eq!(std::fs::read_to_string(root.join(original))?, text);

        app.update(|cx| {
            window.update(cx, |view, window, cx| {
                view.begin_scene_file(false, window, cx)
            })
        })?;
        let _ = app.capture_screenshot(window.into())?;
        for key_name in ["n", "e", "w", "enter"] {
            key(&mut app, window, key_name)?;
        }
        let created = Path::new("scenes/new.json");
        wait_for_scene(&mut app, window, created)?;
        let scene = steelgum::scene_links::read_scene(root, created)?.scene;
        let start = scene.object("player-start").unwrap().uuid;
        assert!(steelgum::scene_links::arrival(&scene, start).is_ok());
        Ok(())
    }

    fn key(
        app: &mut HeadlessAppContext,
        window: WindowHandle<ReviewWindow>,
        key: &str,
    ) -> anyhow::Result<()> {
        app.update_window(window.into(), |_, window, cx| {
            assert!(window.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx));
        })?;
        Ok(())
    }

    fn wait_for_scene(
        app: &mut HeadlessAppContext,
        window: WindowHandle<ReviewWindow>,
        expected: &Path,
    ) -> anyhow::Result<()> {
        let started = Instant::now();
        loop {
            app.run_until_parked();
            if app.update(|cx| {
                window.update(cx, |view, _, _| {
                    !view.loading
                        && view.history_scene() == Some(expected)
                        && view.scene_paths().iter().any(|path| path == expected)
                })
            })? {
                return Ok(());
            }
            anyhow::ensure!(
                started.elapsed() < Duration::from_secs(5),
                "The scene did not open: {}",
                expected.display()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

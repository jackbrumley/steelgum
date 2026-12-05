use crate::ui::tokens::SPACE_2;
use crate::ui::{
    action, sidebar_create_row, sidebar_item, sidebar_list, sidebar_note, sidebar_scroll_list,
};
use gpui::{AnyElement, Context, SharedString, Window, div, prelude::*};
use steelgum::{
    project::{MANIFEST_FILE, ScreenDefinition, create_screen, resolve_project_path},
    scene_edit::SceneEdit,
};

use super::workspace::matches_entry;
use super::{ReviewWindow, Tool};
use steelgum_platform::error_chain::ErrorChain;

#[path = "project_changes.rs"]
mod project_changes;
#[path = "scene_authoring.rs"]
pub(super) mod scene_authoring;
#[path = "screen_edit.rs"]
mod screen_edit;
#[path = "screen_preview.rs"]
mod screen_preview;

const PAUSE_MENU: &str = "pause-menu";

#[derive(Default)]
pub(super) struct DefinitionTools {
    screen: Option<String>,
    screen_draft: Option<screen_edit::ScreenDraft>,
    changes: project_changes::ProjectChanges,
    created_object: Option<String>,
    pub(super) writing: bool,
    authoring: scene_authoring::Authoring,
    pub(super) edit_mode: Option<crate::viewport::EditMode>,
    pub(super) snap: bool,
    pub(super) last_session_log: String,
    pub(super) playtests: super::runner::Playtests,
    pub(super) restart_pending: bool,
}

impl DefinitionTools {
    pub(super) fn has_unsaved_draft(&self) -> bool {
        self.authoring.has_unsaved_draft()
            || self
                .screen_draft
                .as_ref()
                .is_some_and(screen_edit::ScreenDraft::has_changes)
    }
}

impl ReviewWindow {
    fn screens(&self) -> &[ScreenDefinition] {
        self.project
            .manifest
            .as_ref()
            .map_or(&[], |manifest| &manifest.screens)
    }

    pub(super) fn custom_screen(&self) -> Option<&ScreenDefinition> {
        let manifest = self.project.manifest.as_ref()?;
        self.definitions
            .screen
            .as_deref()
            .and_then(|id| self.screens().iter().find(|screen| screen.id == id))
            .or_else(|| {
                manifest
                    .pause_menu
                    .is_none()
                    .then(|| self.screens().first())
                    .flatten()
            })
    }

    pub(super) fn close_screen_draft(&mut self) {
        self.definitions.screen_draft = None;
    }

    pub(super) fn select_screen(&mut self, id: String) {
        if self.definitions.screen.as_ref() != Some(&id) {
            self.definitions.screen_draft = None;
        }
        self.definitions.screen = Some(id);
        self.show_tool(Tool::Ui);
    }

    pub(super) fn screen_title(&self) -> &str {
        self.custom_screen()
            .map_or("Pause Menu", |screen| screen.title.as_str())
    }

    pub(super) fn screen_choices(&self) -> impl Iterator<Item = (&str, &str)> {
        self.project
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.pause_menu.as_ref())
            .map(|_| (PAUSE_MENU, "Pause Menu"))
            .into_iter()
            .chain(
                self.screens()
                    .iter()
                    .map(|screen| (screen.id.as_str(), screen.title.as_str())),
            )
    }

    pub(super) fn screen_navigation(
        &self,
        max_height: gpui::Pixels,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self
            .custom_screen()
            .map_or(PAUSE_MENU, |screen| screen.id.as_str());
        let active = self.menu_open;
        let query = self.child_query(Tool::Ui);
        let list = sidebar_scroll_list("screen-list", max_height).children(
            self.screen_choices()
                .filter(|(id, title)| matches_entry(title, id, &query))
                .map(|(id, title)| {
                    let id = id.to_owned();
                    let selected = self.tool == Some(Tool::Ui) && id == current;
                    div().id(SharedString::from(format!("screen-{id}"))).child(
                        sidebar_item(
                            "screen",
                            div().min_w_0().truncate().child(title.to_owned()),
                            selected,
                        )
                        .tooltip(crate::ui::text_tooltip(title.to_owned()))
                        .tab_stop(active)
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.select_screen(id.clone());
                            cx.notify();
                        })),
                    )
                }),
        );
        sidebar_list()
            .when(
                self.project.source.is_some() && self.project.manifest.is_some(),
                |nav| {
                    nav.child(
                        sidebar_create_row("new-screen", "New Screen")
                            .tab_stop(active)
                            .on_click(cx.listener(|view, _, _, cx| view.new_screen(cx))),
                    )
                },
            )
            .child(list)
            .when(self.project.manifest.is_none(), |nav| {
                nav.child(sidebar_note("No project manifest"))
            })
            .into_any_element()
    }

    pub(super) fn screen_properties(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let active = self.tool == Some(Tool::Ui);
        let screen = self.custom_screen();
        div()
            .flex()
            .flex_col()
            .gap(SPACE_2)
            .when(self.project.source.is_some(), |pane| {
                pane.child(
                    action("open-screen-definition", "Open Definition", false)
                        .tab_stop(active)
                        .on_click(cx.listener(|view, _, _, cx| view.open_definition(true, cx))),
                )
            })
            .when(screen.is_none(), |pane| {
                pane.child(self.pause_menu_panel(window, cx))
            })
            .when_some(screen, |pane, screen| {
                pane.child(self.custom_screen_properties(screen, window, cx))
            })
            .into_any_element()
    }

    pub(super) fn screen_preview(&self) -> Option<AnyElement> {
        if self.tool != Some(Tool::Ui) {
            return None;
        }
        let Some(screen) = self.custom_screen() else {
            return self.pause_menu_preview();
        };
        let draft = self
            .definitions
            .screen_draft
            .as_ref()
            .map(screen_edit::ScreenDraft::value)
            .filter(|draft| draft.id == screen.id);
        let screen = draft.as_ref().unwrap_or(screen);
        Some(screen_preview::preview(screen, self))
    }

    pub(super) fn new_screen(&mut self, cx: &mut Context<Self>) {
        if self.loading || self.definitions.writing || self.pause_menu.saving() {
            return;
        }
        let Some((root, _)) = self.project.source.clone() else {
            return;
        };
        self.definitions.writing = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { create_screen(&root) })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.definitions.writing = false;
                match result {
                    Ok((screen, receipt)) => {
                        view.record_manifest_edit(
                            receipt,
                            format!("create screen '{}'", screen.title),
                        );
                        view.select_screen(screen.id.clone());
                        if let Some(manifest) = view.project.manifest.as_mut()
                            && !manifest.screens.iter().any(|item| item.id == screen.id)
                        {
                            manifest.screens.push(screen);
                        }
                        view.refresh(cx);
                    }
                    Err(error) => view.status = Some(ErrorChain(&error).to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn add_box_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (self.project.source.is_some() && !self.before).then(|| {
            sidebar_create_row("add-box", "Add Box")
                .tab_stop(self.menu_open)
                .on_click(cx.listener(|view, _, _, cx| view.add_scene_box(cx)))
                .into_any_element()
        })
    }

    pub(super) fn open_scene_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.project.source.as_ref()?;
        Some(
            action("open-scene-definition", "Open Definition", false)
                .tab_stop(self.tool == Some(Tool::Objects))
                .on_click(cx.listener(|view, _, _, cx| view.open_definition(false, cx)))
                .into_any_element(),
        )
    }

    fn add_scene_box(&mut self, cx: &mut Context<Self>) {
        let target = self.viewport.target(&self.viewport_view());
        self.queue_scene_edit(SceneEdit::AddBox { target }, cx);
    }

    pub(super) fn select_created_object(&mut self, cx: &mut Context<Self>) {
        if self
            .definitions
            .created_object
            .as_deref()
            .is_some_and(|id| {
                let scene = self.project.review.after();
                scene.object(id).is_some() || scene.group(id).is_some()
            })
            && let Some(id) = self.definitions.created_object.take()
            && self.expanded_tool == Some(Tool::Objects)
        {
            self.before = false;
            self.show_tool(Tool::Objects);
            self.select_object(id, cx);
        }
    }

    fn open_definition(&mut self, screen: bool, cx: &mut Context<Self>) {
        let Some((_, scene)) = self.project.source.as_ref() else {
            return;
        };
        let path = if screen {
            std::path::Path::new(MANIFEST_FILE)
        } else {
            scene.as_path()
        };
        let path = path.to_owned();
        self.open_project_file(&path, cx);
    }

    pub(super) fn open_project_file(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let Some((root, _)) = self.project.source.as_ref() else {
            return;
        };
        let result = resolve_project_path(root, path)
            .map_err(anyhow::Error::from)
            .and_then(|path| {
                let editor = ["VISUAL", "EDITOR"].into_iter().find_map(|variable| {
                    std::env::var(variable)
                        .ok()
                        .filter(|value| !value.trim().is_empty())
                });
                match editor {
                    Some(editor) => open::with_detached(&path, editor),
                    None => open::that_detached(&path),
                }
                .map_err(anyhow::Error::from)
            });
        if let Err(error) = result {
            self.status = Some(format!(
                "Could not open {}: {}",
                path.display(),
                ErrorChain(error.as_ref())
            ));
            cx.notify();
        }
    }
}

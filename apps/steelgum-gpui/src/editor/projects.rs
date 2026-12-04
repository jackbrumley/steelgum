use std::path::PathBuf;

use anyhow::anyhow;
use gpui::{Context, FocusHandle, PathPromptOptions, PromptButton, PromptLevel, Window};
use std::path::Path;
use std::sync::Arc;
use steelgum::{
    project::{ProjectManifest, ProjectSettings, save_project_settings},
    review::SceneReview,
};

use crate::ui::LineInput;

use super::recent::{RecentProject, forget_active_project, recent_projects};
use super::{
    LoadedProject, Project, ReviewWindow, RunState, SourceStamp, Tool, first_selection, starter,
};
use steelgum::error_chain::ErrorChain;

pub(super) struct ProjectControls {
    pub(super) closed: bool,
    pub(super) menu_open: bool,
    pub(super) recent: Vec<RecentProject>,
    pub(super) recent_issue: Option<String>,
    pub(super) settings: Option<SettingsDraft>,
    pub(super) starter: Option<LineInput>,
    pub(super) input_focus: [FocusHandle; 3],
    pub(super) menu_focus: FocusHandle,
    saving: bool,
}

pub(super) struct SettingsDraft {
    original: ProjectSettings,
    expected: String,
    pub(super) fields: [LineInput; 3],
    pub(super) issue: Option<String>,
}

impl SettingsDraft {
    fn new(manifest: &ProjectManifest, expected: String) -> Self {
        Self {
            original: manifest.into(),
            expected,
            fields: [
                manifest.name.clone(),
                manifest.scene.display().to_string(),
                manifest
                    .assets
                    .as_deref()
                    .map_or_else(String::new, |path| path.display().to_string()),
            ]
            .map(LineInput::new),
            issue: None,
        }
    }

    fn values(&self) -> ProjectSettings {
        let [name, scene, assets] = self.fields.each_ref().map(|field| field.text().trim());
        ProjectSettings {
            name: name.to_owned(),
            scene: preserve_path(scene, &self.original.scene),
            assets: (!assets.is_empty()).then(|| {
                self.original
                    .assets
                    .as_ref()
                    .map_or_else(|| PathBuf::from(assets), |path| preserve_path(assets, path))
            }),
        }
    }

    pub(super) fn dirty(&self) -> bool {
        self.values() != self.original
    }
}

fn preserve_path(text: &str, original: &Path) -> PathBuf {
    if text == original.to_string_lossy() {
        original.to_owned()
    } else {
        text.into()
    }
}

#[derive(Clone)]
pub(super) enum ProjectAction {
    Open,
    /// Open a project folder an agent named, without the folder picker.
    Path(PathBuf),
    Recent(RecentProject),
    Create(String),
    Close,
    Example,
}

impl ProjectControls {
    pub(super) fn new(cx: &mut Context<ReviewWindow>) -> Self {
        let mut controls = Self {
            closed: false,
            menu_open: false,
            recent: Vec::new(),
            recent_issue: None,
            settings: None,
            starter: None,
            input_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            menu_focus: cx.focus_handle().tab_stop(true),
            saving: false,
        };
        controls.read_recent();
        controls
    }

    pub(super) fn read_recent(&mut self) {
        match recent_projects() {
            Ok(recent) => {
                self.recent = recent;
                self.recent_issue = None;
            }
            Err(error) => {
                self.recent_issue = Some(format!(
                    "Could not load recent projects: {}",
                    ErrorChain(error.as_ref())
                ))
            }
        }
    }

    pub(super) fn saving(&self) -> bool {
        self.saving
    }
}

impl ReviewWindow {
    pub(crate) fn start_closed(&mut self) {
        self.projects.closed = true;
        self.selected = None;
    }

    pub(super) fn project_busy(&self) -> bool {
        self.run_state.busy() || self.project_edit_busy()
    }

    pub(super) fn project_edit_busy(&self) -> bool {
        self.loading
            || self.pause_menu.saving()
            || self.definitions.writing
            || self.importing_asset()
            || self.rename.as_ref().is_some_and(|draft| draft.saving())
            || self.projects.saving
    }

    pub(super) fn has_project_draft(&self) -> bool {
        self.projects
            .settings
            .as_ref()
            .is_some_and(SettingsDraft::dirty)
            || self
                .rename
                .as_ref()
                .is_some_and(|draft| draft.has_changes())
            || self.definitions.has_unsaved_draft()
            || self.has_scene_file_draft()
            || self.pause_menu.has_changes()
            || self.review_draft.has_uncopied_note()
    }

    pub(super) fn toggle_project_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.projects.menu_open = !self.projects.menu_open;
        if self.projects.menu_open {
            self.projects.read_recent();
            self.projects.menu_focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn open_project_settings(&mut self) {
        self.projects.menu_open = false;
        self.show_tool(Tool::Project);
    }

    pub(super) fn sync_project_settings(&mut self) {
        if !self.projects.saving
            && self.projects.settings.is_some()
            && self
                .projects
                .settings
                .as_ref()
                .is_none_or(|draft| !draft.dirty())
        {
            self.reset_project_settings();
        }
    }

    pub(super) fn reset_project_settings(&mut self) {
        self.projects.settings = self
            .project
            .manifest
            .as_ref()
            .zip(self.project.manifest_text.as_ref())
            .map(|(manifest, expected)| SettingsDraft::new(manifest, expected.clone()));
    }

    pub(super) fn save_settings(&mut self, cx: &mut Context<Self>) {
        if self.project_busy() {
            return;
        }
        let Some(draft) = &mut self.projects.settings else {
            return;
        };
        let Some((root, _)) = &self.project.source else {
            return;
        };
        if !draft.dirty() {
            return;
        }
        let settings = draft.values();
        let description = match (
            settings.name != draft.original.name,
            settings.scene != draft.original.scene,
            settings.assets != draft.original.assets,
        ) {
            (true, false, false) => "rename project",
            (false, true, false) => "change starting scene",
            (false, false, true) => "change assets folder",
            _ => "edit project settings",
        };
        let root = root.clone();
        let expected = draft.expected.clone();
        self.projects.saving = true;
        self.definitions.writing = true;
        draft.issue = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let manifest_stamp = SourceStamp::read_manifest(&root);
                    let (review, receipt) = save_project_settings(&root, &expected, &settings)?;
                    let switched = review.map(|review| {
                        let stamp =
                            SourceStamp::read_with_manifest(&root, &settings.scene, manifest_stamp);
                        (settings.scene.clone(), review, stamp)
                    });
                    Ok::<_, steelgum::project::ProjectError>((settings, receipt, switched))
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.projects.saving = false;
                view.definitions.writing = false;
                match result {
                    Ok((settings, receipt, switched)) => {
                        let refresh_assets = view
                            .project
                            .manifest
                            .as_ref()
                            .is_some_and(|manifest| manifest.assets != settings.assets);
                        if let Some(manifest) = &mut view.project.manifest {
                            manifest.name = settings.name.clone();
                            manifest.scene = settings.scene;
                            manifest.assets = settings.assets;
                        }
                        view.project.name = settings.name;
                        view.record_manifest_edit(receipt, description);
                        if refresh_assets {
                            view.assets = Default::default();
                        }
                        if let Some((scene, review, stamp)) = switched {
                            view.switch_to_starting_scene(scene, review, stamp, cx);
                        }
                        view.projects.settings = None;
                        view.remember_project();
                        view.refresh(cx);
                    }
                    Err(error) => {
                        if let Some(draft) = &mut view.projects.settings {
                            draft.issue = Some(ErrorChain(&error).to_string());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn switch_to_starting_scene(
        &mut self,
        scene: PathBuf,
        review: SceneReview,
        stamp: SourceStamp,
        cx: &mut Context<Self>,
    ) {
        let Some((_, current)) = &mut self.project.source else {
            return;
        };
        *current = scene;
        self.selected = first_selection(&review);
        self.project.review = Arc::new(review);
        self.project.initial_stamp = Some(stamp);
        self.before = false;
        self.rename = None;
        self.review_draft = Default::default();
        self.focus = false;
        self.viewport.reset_pan();
        self.apply_scene_start_camera();
        self.watch_project(cx);
    }

    /// Why the window cannot switch projects now without losing work.
    pub(super) fn project_switch_blocked(&self) -> Option<&'static str> {
        if self.project_busy() {
            Some("A project job or save is in progress")
        } else if self.has_project_draft() {
            Some("The window has unsaved project edits")
        } else {
            None
        }
    }

    /// Open a project for an editor command. Loading continues in the
    /// background; the window state reports it as busy until it finishes.
    pub(super) fn open_project_for_command(
        &mut self,
        action: ProjectAction,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if let Some(reason) = self.project_switch_blocked() {
            anyhow::bail!("{reason}.");
        }
        self.projects.menu_open = false;
        self.load_project(action, cx);
        Ok(())
    }

    pub(super) fn begin_starter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.projects.menu_open = false;
        if self.projects.starter.is_none() {
            self.projects.starter = Some(LineInput::new("New Game".to_owned()));
        }
        // Keep the current project's drafts until creation actually succeeds.
        self.tool = Some(Tool::Starter);
        self.closing_pane = None;
        self.projects.input_focus[0].focus(window, cx);
        cx.notify();
    }

    pub(super) fn project_action(
        &mut self,
        action: ProjectAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.projects.menu_open = false;
        cx.notify();
        if self.project_busy() {
            return;
        }
        if !self.has_project_draft() {
            self.apply_project_action(action, cx);
            return;
        }
        cx.spawn_in(window, async move |view, cx| {
            if cx
                .prompt(
                    PromptLevel::Warning,
                    "Discard unsaved project edits?",
                    Some("Switching projects will clear your current drafts."),
                    &[
                        PromptButton::cancel("Keep Editing"),
                        PromptButton::new("Discard Changes"),
                    ],
                )
                .await
                == Ok(1)
            {
                let _ = view.update(cx, |view, cx| view.apply_project_action(action, cx));
            }
        })
        .detach();
    }

    fn apply_project_action(&mut self, action: ProjectAction, cx: &mut Context<Self>) {
        if self.project_busy() {
            return;
        }
        match action {
            ProjectAction::Close | ProjectAction::Example => {
                let closed = matches!(action, ProjectAction::Close);
                match crate::demo() {
                    Ok(review) => {
                        self.install_project(Project::demo(review), closed, cx);
                        if let Err(error) = forget_active_project() {
                            self.status = Some(format!(
                                "Could not clear the active project: {}",
                                ErrorChain(error.as_ref())
                            ));
                        }
                    }
                    Err(error) => {
                        self.status = Some(format!(
                            "Could not open the bundled example: {}",
                            ErrorChain(error.as_ref())
                        ))
                    }
                }
                cx.notify();
            }
            _ => self.load_project(action, cx),
        }
    }

    fn load_project(&mut self, action: ProjectAction, cx: &mut Context<Self>) {
        let picker = match action {
            ProjectAction::Open | ProjectAction::Create(_) => Some(
                cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some(
                        match action {
                            ProjectAction::Create(_) => {
                                "Choose a parent folder for the new project"
                            }
                            _ => "Open a Steelgum project",
                        }
                        .into(),
                    ),
                }),
            ),
            _ => None,
        };
        self.loading = true;
        self.status = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let selected = match picker {
                Some(picker) => match picker.await {
                    Ok(result) => result.map(|paths| paths.and_then(|mut paths| paths.pop())),
                    Err(error) => Err(anyhow!(
                        "Could not open the folder picker: {}",
                        ErrorChain(&error)
                    )),
                },
                None => Ok(None),
            };
            let loaded = cx
                .background_executor()
                .spawn(async move {
                    let loaded = match action {
                        ProjectAction::Open => selected?
                            .map(|path| LoadedProject::read(path, None))
                            .transpose()?,
                        ProjectAction::Create(name) => selected?
                            .map(|path| starter::create(path, &name))
                            .transpose()?,
                        ProjectAction::Path(path) => Some(LoadedProject::read(path, None)?),
                        ProjectAction::Recent(entry) => Some(entry.load()?),
                        _ => unreachable!(
                            "project actions requiring no picker are handled before loading"
                        ),
                    };
                    Ok::<_, anyhow::Error>(loaded)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.loading = false;
                match loaded {
                    Ok(Some(project)) => {
                        view.install_project(project.into_project(), false, cx);
                        view.remember_project();
                    }
                    Ok(None) => {}
                    Err(error) => view.status = Some(ErrorChain(error.as_ref()).to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn remember_project(&mut self) {
        if let Err(error) = self.project.remember() {
            self.status = Some(format!(
                "Could not remember this project: {}",
                ErrorChain(error.as_ref())
            ));
        }
        self.projects.read_recent();
    }

    fn install_project(&mut self, project: Project, closed: bool, cx: &mut Context<Self>) {
        self.selected = (!closed)
            .then(|| first_selection(&project.review))
            .flatten();
        self.project = project;
        self.last_project_error = None;
        self.projects.closed = closed;
        self.scenes = Default::default();
        self.play_from_start = true;
        self.projects.settings = None;
        self.projects.starter = None;
        self.status = None;
        self.watch_project(cx);
        self.before = false;
        self.review_draft = Default::default();
        self.rename = None;
        self.pause_menu.clear();
        self.definitions = Default::default();
        self.pending_deletion = None;
        self.assets = Default::default();
        self.focus = false;
        self.viewport.reset_pan();
        self.viewport.set_paused(false);
        self.run_state = RunState::Idle;
        self.play_panel = Default::default();
        self.session_telemetry = Default::default();
        self.scene_event_marker = None;
        self.expanded_tool = None;
        self.search.clear();
        self.tool = None;
        self.closing_pane = None;
        self.apply_scene_start_camera();
    }
}

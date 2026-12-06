use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use gpui::{AnyWindowHandle, Context, FocusHandle, ScrollHandle, Task, Window};
use steelgum::{materials::MaterialLibrary, project::ProjectManifest, review::SceneReview};

use crate::viewport::{View, Viewport};

pub(crate) mod agent;
mod agent_panel;
mod agent_window;
mod asset_import_form;
mod asset_studio;
mod assets;
mod bridge;
mod definitions;
mod deletion;
mod gameplay_bindings;
pub(crate) mod layout;
mod live_refresh;
mod manifest_targets;
mod object_groups;
mod object_references;
mod object_rename;
mod pause_menu;
mod position_display;
mod projects;
pub(crate) mod recent;
mod recipes;
mod review_request;
mod runner;
mod scenes;
mod setup;
mod starter;
mod workspace;

pub(crate) use bridge::scene_sha256;
use live_refresh::SourceWatch;
use review_request::ReviewDraft;
pub(crate) use runner::{capture_directory, tail};
pub(crate) use scenes::discover_scenes;
pub(crate) use workspace::commands::OPEN_PROJECT_COMMAND;

use runner::{Job, JobControl, RunState};
use workspace::Tool;

/// Every registered editor command's ID and title, for the capability index.
pub(crate) fn command_titles() -> Vec<(&'static str, &'static str)> {
    workspace::commands::all()
        .map(|command| (command.id, command.title))
        .collect()
}

/// The scene a folder without `steelgum.json` opens.
const ROOM_PATH: &str = "scenes/room.json";
pub(crate) struct Project {
    pub(crate) name: String,
    manifest: Option<ProjectManifest>,
    manifest_text: Option<String>,
    /// The files and labels of the scenes and objects the manifest names.
    targets: manifest_targets::ManifestTargets,
    /// The project's validated `materials.json`, if it has one.
    materials: Option<Arc<MaterialLibrary>>,
    pub(crate) source: Option<(PathBuf, PathBuf)>,
    initial_watch: Option<SourceWatch>,
    pub(crate) review: Arc<SceneReview>,
}

impl Project {
    pub fn demo(review: SceneReview) -> Self {
        Self {
            name: "Door Game example".into(),
            manifest: None,
            manifest_text: None,
            targets: manifest_targets::ManifestTargets::default(),
            materials: None,
            source: None,
            initial_watch: None,
            review: Arc::new(review),
        }
    }

    /// Use a newly read manifest and its text, and read the scenes and
    /// objects it names.
    fn set_manifest(&mut self, manifest: Option<ProjectManifest>, text: Option<String>) {
        self.targets = match (&self.source, &manifest) {
            (Some((root, _)), Some(manifest)) => {
                manifest_targets::ManifestTargets::load(root, manifest)
            }
            _ => manifest_targets::ManifestTargets::default(),
        };
        if let Some(problem) = self.targets.problem() {
            steelgum_platform::log::warn(format_args!("steelgum.json: {problem}"));
        }
        self.manifest = manifest;
        self.manifest_text = text;
    }

    pub fn open(repo: PathBuf, path: PathBuf) -> Result<Self> {
        Ok(LoadedProject::read(repo, Some(path))?.into_project())
    }

    pub fn discover(repo: PathBuf) -> Result<Self> {
        Ok(LoadedProject::read(repo, None)?.into_project())
    }

    fn name_for(repo: &Path, manifest: Option<&ProjectManifest>) -> String {
        manifest.map_or_else(
            || {
                repo.file_name()
                    .unwrap_or(repo.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            },
            |manifest| manifest.name.clone(),
        )
    }
}

struct LoadedProject {
    manifest: Option<ProjectManifest>,
    manifest_text: Option<String>,
    materials: Option<Arc<MaterialLibrary>>,
    repo: PathBuf,
    path: PathBuf,
    watch: SourceWatch,
    review: SceneReview,
}

impl LoadedProject {
    fn read(repo: PathBuf, path: Option<PathBuf>) -> Result<Self> {
        let repo = repo.canonicalize()?;
        let watch = SourceWatch::start(&repo);
        let (manifest, manifest_text) = read_manifest(&repo)?;
        let materials = read_materials(&repo)?;
        let path = match (path, &manifest) {
            (Some(path), _) => path,
            (None, Some(manifest)) => manifest.starting_scene(&repo)?,
            (None, None) => Some(PathBuf::from(ROOM_PATH))
                .filter(|path| repo.join(path).is_file())
                .ok_or_else(|| {
                    anyhow!("No steelgum.json or supported scene in {}", repo.display())
                })?,
        };
        // Follow before reading so an edit during the read is still eligible
        // for the next live refresh.
        let watch = watch.follow_scene(&path);
        let review = SceneReview::from_git(&repo, &path)?;
        Ok(Self {
            manifest,
            manifest_text,
            materials,
            repo,
            path,
            watch,
            review,
        })
    }

    fn into_project(self) -> Project {
        let name = Project::name_for(&self.repo, self.manifest.as_ref());
        let mut project = Project {
            name,
            manifest: None,
            manifest_text: None,
            targets: manifest_targets::ManifestTargets::default(),
            materials: self.materials,
            source: Some((self.repo, self.path)),
            initial_watch: Some(self.watch),
            review: Arc::new(self.review),
        };
        project.set_manifest(self.manifest, self.manifest_text);
        project
    }
}

fn read_manifest(repo: &Path) -> Result<(Option<ProjectManifest>, Option<String>)> {
    Ok(match ProjectManifest::discover_with_text(repo)? {
        Some((manifest, text)) => (Some(manifest), Some(text)),
        None => (None, None),
    })
}

/// Read and validate the material library, including its texture files.
fn read_materials(repo: &Path) -> Result<Option<Arc<MaterialLibrary>>> {
    Ok(MaterialLibrary::load(repo)?.map(Arc::new))
}

pub(crate) struct ReviewWindow {
    pub(crate) settings: crate::settings::Settings,
    navigation_scroll: ScrollHandle,
    project: Project,
    before: bool,
    selected: Option<String>,
    /// Objects selected with Shift+click besides `selected`, oldest first.
    extra_selection: Vec<String>,
    review_draft: ReviewDraft,
    assets: assets::AssetBrowser,
    recipes: recipes::RecipePanel,
    studio: asset_studio::AssetStudio,
    rename: Option<object_rename::RenameDraft>,
    references: Option<object_references::ObjectReferences>,
    groups: object_groups::GroupState,
    rename_focus: FocusHandle,
    pause_menu: pause_menu::MenuEditor,
    definitions: definitions::DefinitionTools,
    pending_deletion: Option<deletion::DeleteTarget>,
    objects_focus: FocusHandle,
    review_focus: FocusHandle,
    objects_scroll: ScrollHandle,
    focus: bool,
    status: Option<String>,
    loading: bool,
    live_refresh: Option<Task<()>>,
    agent_bridge: Option<crate::live_bridge::Bridge>,
    /// The native window, so live requests can run commands and capture it.
    window_handle: Option<AnyWindowHandle>,
    panel_bounds: agent_window::PanelBounds,
    palette: workspace::CommandPalette,
    refresh_requested: bool,
    live_issue: Option<String>,
    /// The last project, when it could not be reopened at startup.
    pub(crate) last_project_error: Option<recent::ProjectLoadError>,
    viewport: Viewport,
    project_controls: workspace::ProjectControls,
    viewport_focus: FocusHandle,
    viewport_fps: u32,
    top_down: bool,
    menu_open: bool,
    projects: projects::ProjectControls,
    scenes: scenes::SceneBrowser,
    play_from_start: bool,
    navigation_width: f32,
    properties_width: f32,
    resize_origin: Option<(workspace::Sidebar, gpui::Pixels, f32)>,
    expanded_tool: Option<Tool>,
    tool: Option<Tool>,
    closing_pane: Option<Tool>,
    search_focus: FocusHandle,
    workspace_focus: FocusHandle,
    search: String,
    release: bool,
    build_profile_focus: [FocusHandle; 2],
    hovered_build_profile: Option<usize>,
    hovered_tool: Option<Tool>,
    run_state: RunState,
    play_panel: workspace::PlayPanel,
    play_text_focus: FocusHandle,
    job_control: Option<JobControl>,
    session_telemetry: runner::SessionTelemetry,
    scene_event_marker: Option<steelgum::telemetry::SceneEvent>,
    job_progress: Option<String>,
    agents: agent_panel::AgentPanel,
    setup: setup::SetupState,
}

impl ReviewWindow {
    pub fn new(project: Project, cx: &mut Context<Self>) -> Self {
        Self::sample_viewport_fps(cx);
        let viewport = Viewport::default();
        viewport.observe(cx);
        let studio = asset_studio::AssetStudio::default();
        studio.viewport.observe(cx);
        let selected = first_selection(&project.review);
        let (layout, layout_notice) = layout::LayoutFile::load();
        let navigation_width = layout
            .navigation_width
            .unwrap_or(recent::DEFAULT_SIDEBAR_WIDTH);
        let properties_width = layout.properties_width.unwrap_or(workspace::PANE_WIDTH);
        let mut window = Self {
            settings: Default::default(),
            navigation_scroll: ScrollHandle::new(),
            project,
            before: false,
            selected,
            extra_selection: Vec::new(),
            review_draft: ReviewDraft::default(),
            assets: assets::AssetBrowser::default(),
            recipes: recipes::RecipePanel::default(),
            studio,
            rename: None,
            references: None,
            groups: Default::default(),
            rename_focus: cx.focus_handle(),
            pause_menu: pause_menu::MenuEditor::new(cx),
            definitions: Default::default(),
            pending_deletion: None,
            objects_focus: cx.focus_handle(),
            review_focus: cx.focus_handle().tab_stop(true),
            objects_scroll: ScrollHandle::new(),
            focus: false,
            status: layout_notice,
            loading: false,
            live_refresh: None,
            agent_bridge: None,
            window_handle: None,
            panel_bounds: Default::default(),
            palette: workspace::CommandPalette::new(cx),
            refresh_requested: false,
            live_issue: None,
            last_project_error: None,
            viewport,
            project_controls: Default::default(),
            viewport_focus: cx.focus_handle(),
            viewport_fps: 0,
            top_down: false,
            menu_open: true,
            projects: projects::ProjectControls::new(cx),
            scenes: Default::default(),
            play_from_start: true,
            navigation_width,
            properties_width,
            resize_origin: None,
            expanded_tool: None,
            tool: None,
            closing_pane: None,
            search_focus: cx.focus_handle().tab_stop(true),
            workspace_focus: cx.focus_handle(),
            search: String::new(),
            release: false,
            build_profile_focus: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            hovered_build_profile: None,
            hovered_tool: None,
            run_state: RunState::Idle,
            play_panel: Default::default(),
            play_text_focus: cx.focus_handle(),
            job_control: None,
            session_telemetry: Default::default(),
            scene_event_marker: None,
            job_progress: None,
            agents: Default::default(),
            setup: setup::SetupState::new(),
        };
        window.apply_scene_start_camera();
        window.watch_project(cx);
        window
    }

    fn viewport_view(&self) -> View {
        let rendering = self
            .project
            .manifest
            .as_ref()
            .and_then(|manifest| manifest.rendering.clone());
        let render_scene = rendering.as_ref().and_then(|rendering| {
            self.project.source.as_ref()?;
            rendering.scene_index(self.project.review.after().uuid())
        });
        View {
            review: Arc::clone(&self.project.review),
            project_root: self.project.source.as_ref().map(|(root, _)| root.clone()),
            rendering,
            render_scene,
            materials: self.project.materials.clone(),
            files: self.project.targets.files(),
            clock: self.preview_clock(),
            before: self.before,
            selection: self.selected.clone(),
            highlighted: self.highlighted_objects(),
            focus: self.focus && self.selected.is_some(),
            top_down: self.top_down,
            edit_mode: self.viewport_edit_mode(),
            snap: self.snap_transform(),
            preview: None,
            active_handle: None,
            quality: self.settings.viewport.quality,
            event_position: self
                .scene_event_marker
                .as_ref()
                .filter(|event| {
                    !self.before
                        && self
                            .project
                            .source
                            .as_ref()
                            .is_some_and(|(_, scene)| *scene == event.scene)
                })
                .and_then(|event| event.position),
            covered_right: self.panel_bounds.covered_right(),
        }
    }

    pub(crate) fn set_startup_notice(&mut self, notice: Option<String>) {
        self.status = notice.or(self.status.take());
    }

    fn sample_viewport_fps(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut previous_frames = 0;
            let mut sampled_at = Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                if this
                    .update(cx, |view, cx| {
                        let now = Instant::now();
                        let frames = view.viewport.rendered_frames();
                        let fps = (frames.saturating_sub(previous_frames) as f64
                            / now.duration_since(sampled_at).as_secs_f64())
                        .round() as u32;
                        previous_frames = frames;
                        sampled_at = now;
                        if view.viewport_fps != fps {
                            view.viewport_fps = fps;
                            if view.settings.viewport.show_fps {
                                cx.notify();
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_handle = Some(window.window_handle());
        self.viewport
            .observe_window(&self.viewport_focus, window, cx);
        self.workspace_focus.focus(window, cx);
    }
}

fn first_selection(review: &SceneReview) -> Option<String> {
    review
        .changes()
        .iter()
        .find(|change| change.id == "plate")
        .or_else(|| review.changes().first())
        .map(|change| change.id.clone())
}

fn label(id: &str) -> String {
    if id == "plate" {
        "Pressure plate".into()
    } else {
        let name = id.replace(['-', '_'], " ");
        let mut chars = name.chars();
        chars.next().map_or_else(String::new, |first| {
            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
        })
    }
}

#[cfg(all(test, target_os = "linux"))]
#[path = "editor/viewport_tests.rs"]
mod tests;

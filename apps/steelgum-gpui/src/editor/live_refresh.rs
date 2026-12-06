use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use gpui::Context;
use steelgum::materials::MaterialLibrary;
use steelgum::project::ProjectManifest;
use steelgum::reload::ProjectWatcher;
use steelgum::review::SceneReview;

use super::{Project, ReviewDraft, ReviewWindow, Tool, read_manifest, read_materials};
use steelgum_platform::error_chain::ErrorChain;

const POLL_INTERVAL: Duration = Duration::from_millis(750);

/// What the editor follows for a live refresh: the engine's project watcher
/// and the Git base the review compares against.
pub(super) struct SourceWatch {
    files: ProjectWatcher,
    head: Result<String, String>,
}

impl SourceWatch {
    /// Follow the manifest, its registered documents and the Git base. Start
    /// before reading the manifest, so an edit during the read still
    /// triggers the next refresh.
    pub(super) fn start(repo: &Path) -> Self {
        Self {
            files: ProjectWatcher::new(repo),
            head: worktree_head(repo),
        }
    }

    /// Follow the open scene as well. Call before reading the scene.
    pub(super) fn follow_scene(mut self, scene: &Path) -> Self {
        self.files.watch_scene(scene);
        self
    }

    /// Whether a followed file or the Git base changed since the last check.
    fn changed(&mut self) -> bool {
        let files = !self.files.changes().is_empty();
        let head = worktree_head(self.files.root());
        let moved = head != self.head;
        self.head = head;
        files || moved
    }
}

fn worktree_head(repo: &Path) -> Result<String, String> {
    SceneReview::worktree_head(repo).map_err(|error| ErrorChain(&error).to_string())
}

pub(super) struct ProjectRefresh {
    manifest: Option<ProjectManifest>,
    manifest_text: Option<String>,
    materials: Option<Arc<MaterialLibrary>>,
    review: SceneReview,
}

impl ProjectRefresh {
    pub(super) fn read(repo: &Path, scene: &Path) -> Result<Self, String> {
        let (manifest, manifest_text) =
            read_manifest(repo).map_err(|error| ErrorChain(error.as_ref()).to_string())?;
        let materials =
            read_materials(repo).map_err(|error| ErrorChain(error.as_ref()).to_string())?;
        let review =
            SceneReview::from_git(repo, scene).map_err(|error| ErrorChain(&error).to_string())?;
        Ok(Self {
            manifest,
            manifest_text,
            materials,
            review,
        })
    }
}

/// Waits for edits to settle: a change is refreshed once a later check
/// finds nothing new, so a save still being written is not read half done.
struct RefreshDetector {
    watch: SourceWatch,
    /// A change was seen that no applied refresh has covered yet.
    dirty: bool,
}

impl RefreshDetector {
    fn new(watch: SourceWatch) -> Self {
        Self {
            watch,
            dirty: false,
        }
    }

    /// Check the followed files and say whether to refresh now.
    fn ready(&mut self, manual: bool) -> bool {
        let settled = !self.watch.changed();
        self.dirty |= !settled;
        manual || (self.dirty && settled)
    }
}

impl ReviewWindow {
    pub(super) fn watch_project(&mut self, cx: &mut Context<Self>) {
        // Dropping the old task cancels the foreground loop before its result
        // can be applied to the newly opened project.
        self.live_refresh = None;
        self.live_issue = None;
        self.refresh_requested = false;
        self.watch_agent_activity(cx);
        self.forget_studio_project();
        let Some(((repo, scene), watch)) = self
            .project
            .source
            .clone()
            .zip(self.project.initial_watch.take())
        else {
            return;
        };
        self.live_refresh = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let mut detector = RefreshDetector::new(watch);
            loop {
                executor.timer(POLL_INTERVAL).await;
                let Ok((opening, manual)) = this.update(cx, |window, _| {
                    if window.loading || window.definitions.writing {
                        (true, false)
                    } else {
                        (false, std::mem::take(&mut window.refresh_requested))
                    }
                }) else {
                    break;
                };
                if opening {
                    continue;
                }
                // The detector reads files, so it moves to the background and back.
                let (checked, ready) = executor
                    .spawn(async move {
                        let ready = detector.ready(manual);
                        (detector, ready)
                    })
                    .await;
                detector = checked;
                if !ready {
                    continue;
                }
                let Ok((revision, manifest_text)) = this.update(cx, |window, _| {
                    (
                        Arc::clone(&window.project.review),
                        window.project.manifest_text.clone(),
                    )
                }) else {
                    break;
                };
                let loaded = {
                    let repo = repo.clone();
                    let scene = scene.clone();
                    executor
                        .spawn(async move { ProjectRefresh::read(&repo, &scene) })
                        .await
                };
                let Ok(applied) = this.update(cx, |window, cx| {
                    if window.loading
                        || window.definitions.writing
                        || !Arc::ptr_eq(&window.project.review, &revision)
                        || window.project.manifest_text != manifest_text
                    {
                        // A write, newer review, or cancelled picker leaves the change for another check.
                        return false;
                    }
                    window.apply_refresh(loaded, cx);
                    cx.notify();
                    true
                }) else {
                    break;
                };
                if applied {
                    // Retry a failed parse only when the project files or Git base
                    // changes again, or the user requests a manual refresh.
                    detector.dirty = false;
                }
            }
        }));
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        if !self.loading && self.live_refresh.is_some() {
            self.refresh_requested = true;
            self.status = None;
            cx.notify();
        }
    }

    pub(super) fn apply_refresh(
        &mut self,
        loaded: Result<ProjectRefresh, String>,
        cx: &mut Context<Self>,
    ) {
        match loaded {
            Ok(ProjectRefresh {
                manifest,
                manifest_text,
                materials,
                review,
            }) => {
                let old_assets = self
                    .project
                    .manifest
                    .as_ref()
                    .and_then(|project| project.assets.as_ref());
                let new_assets = manifest
                    .as_ref()
                    .and_then(|project| project.assets.as_ref());
                let refresh_assets =
                    self.expanded_tool == Some(Tool::Assets) && old_assets != new_assets;
                if let Some((repo, _)) = &self.project.source {
                    self.project.name = Project::name_for(repo, manifest.as_ref());
                }
                self.project.manifest = manifest;
                self.project.manifest_text = manifest_text;
                // Keep the loaded textures when the library text is unchanged.
                if self.project.materials != materials {
                    self.project.materials = materials;
                }
                self.sync_project_settings();
                if refresh_assets {
                    self.refresh_assets(cx);
                }
                if self.selected.as_ref().is_some_and(|id| {
                    review.before().object(id).is_none() && review.after().object(id).is_none()
                }) {
                    self.selected = None;
                    self.rename = None;
                    self.review_draft = ReviewDraft::default();
                    self.focus = false;
                }
                if review.working_text() != self.project.review.working_text() {
                    self.scene_event_marker = None;
                }
                self.project.review = Arc::new(review);
                self.reconcile_history();
                self.select_created_object(cx);
                self.reveal_selected_object();
                self.live_issue = None;
            }
            Err(error) => self.live_issue = Some(error),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::process::Command;
    use std::sync::Arc;

    use anyhow::{Result, ensure};
    use gpui::{AppContext, HeadlessAppContext};
    use gpui_wgpu::CosmicTextSystem;
    use steelgum::project::MANIFEST_FILE;

    use super::*;

    #[test]
    fn live_refresh_preserves_the_scene_on_failure_and_recovers() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let repo = directory.path();
        let relative = Path::new("scenes/room.json");
        let path = repo.join(relative);
        std::fs::create_dir(repo.join("scenes"))?;
        let sample = crate::demo()?;
        std::fs::write(&path, sample.before().to_json()?)?;
        git(repo, &["init", "-q"])?;
        git(repo, &["add", "scenes/room.json"])?;
        git(repo, &["commit", "-qm", "Initial scene"])?;
        let project = Project::open(repo.to_owned(), relative.to_owned())?;
        let mut app = HeadlessAppContext::new(Arc::new(CosmicTextSystem::new("sans-serif")));
        let view = app.new(|cx| {
            let mut view = ReviewWindow::new(project, cx);
            view.selected = Some("plate".into());
            view.before = true;
            view.focus = true;
            view.top_down = true;
            view
        });
        app.run_until_parked();

        std::fs::write(&path, "{")?;
        tick(&app);
        app.update(|cx| {
            assert!(
                view.read(cx).live_issue.is_none(),
                "debounce an unfinished save"
            )
        });
        tick(&app);
        app.update(|cx| {
            let view = view.read(cx);
            assert!(view.live_issue.is_some());
            assert_eq!(
                view.project.review.after().object("plate").unwrap().color,
                [45, 149, 236]
            );
        });

        std::fs::write(&path, sample.after().to_json()?)?;
        tick(&app);
        tick(&app);
        let old_head = app.update(|cx| {
            let view = view.read(cx);
            assert!(view.live_issue.is_none());
            assert_eq!(view.selected.as_deref(), Some("plate"));
            assert!(view.before && view.focus && view.top_down);
            assert_eq!(
                view.project.review.after().object("plate").unwrap().color,
                [224, 69, 81]
            );
            assert!(
                view.project
                    .review
                    .changes()
                    .iter()
                    .any(|change| change.id == "plate")
            );
            view.project.review.base_revision().unwrap().to_owned()
        });

        git(repo, &["add", "scenes/room.json"])?;
        git(repo, &["commit", "-qm", "Updated scene"])?;
        tick(&app);
        tick(&app);
        app.update(|cx| {
            let view = view.read(cx);
            assert_ne!(view.project.review.base_revision(), Some(old_head.as_str()));
            assert!(view.project.review.changes().is_empty());
            assert_eq!(view.selected.as_deref(), Some("plate"));
            assert!(!view.project.can_run());
        });

        // The manifest can gain a runner without touching the open scene or Git HEAD.
        std::fs::write(
            repo.join(MANIFEST_FILE),
            r#"{
                "kind": "steelgum.project",
                "version": 2,
                "uuid": "01900000-0000-7000-8000-000000000000",
                "name": "Live runner",
                "scene": "scenes/room.json",
                "runner": {"manifest": "Cargo.toml", "binary": "live-runner"}
            }"#,
        )?;
        tick(&app);
        tick(&app);
        app.update(|cx| {
            let view = view.read(cx);
            assert!(view.project.can_run());
            assert_eq!(view.project.name, "Live runner");
            assert_eq!(view.selected.as_deref(), Some("plate"));
        });

        std::fs::write(repo.join(MANIFEST_FILE), "{")?;
        tick(&app);
        tick(&app);
        app.update(|cx| {
            let view = view.read(cx);
            assert!(
                view.live_issue
                    .as_deref()
                    .is_some_and(|issue| issue.contains(MANIFEST_FILE))
            );
            assert!(view.project.can_run(), "keep the last valid runner");
        });
        Ok(())
    }

    fn tick(app: &HeadlessAppContext) {
        app.advance_clock(POLL_INTERVAL);
        app.run_until_parked();
    }

    fn git(repo: &Path, args: &[&str]) -> Result<()> {
        let output = Command::new("git")
            .current_dir(repo)
            .args([
                "-c",
                "user.name=Steelgum",
                "-c",
                "user.email=steelgum@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "Git {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }
}

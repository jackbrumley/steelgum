//! Live reload of authored data into a running game.
//!
//! A game adds [`LiveReloadPlugin`] once. While it runs, the plugin polls
//! the project's registered documents and the scenes the game shows (see
//! `steelgum::reload`), and writes a message for each validated change. Each
//! engine system that owns a kind of data applies it in its own hook,
//! registered with [`LiveReloadApp::on_reload`] for a document kind or
//! [`LiveReloadApp::on_scene_reload`] for scenes. A rejected change is logged
//! and sent as [`ReloadRejected`]; the game keeps its last valid data.
//!
//! The editor's Play sets `STEELGUM_LIVE_RELOAD=1`, which turns polling on.
//! Without it, the plugin only registers its messages, so an installed game
//! never polls its files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bevy::ecs::schedule::ScheduleConfigs;
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use serde_json::Value;
use steelgum::Scene;
use steelgum::error_chain::ErrorChain;
use steelgum::kinds::EngineKind;
use steelgum::reload::{ProjectWatcher, Reload};

/// The environment variable that turns polling on when set to `1`.
pub const ENABLE_VARIABLE: &str = "STEELGUM_LIVE_RELOAD";
const DEFAULT_INTERVAL: Duration = Duration::from_millis(250);

/// Polls the project folder and writes reload messages.
pub struct LiveReloadPlugin {
    root: PathBuf,
    interval: Duration,
    enabled: Option<bool>,
}

impl LiveReloadPlugin {
    /// Follow the project whose `steelgum.json` is in `root`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            interval: DEFAULT_INTERVAL,
            enabled: None,
        }
    }

    /// How often to read the followed files. The default is 250 ms.
    pub fn poll_every(mut self, interval: Duration) -> Self {
        self.interval = interval;
        self
    }

    /// Turn polling on or off regardless of `STEELGUM_LIVE_RELOAD`.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = Some(enabled);
        self
    }
}

impl Plugin for LiveReloadPlugin {
    fn build(&self, app: &mut App) {
        add_messages(app);
        app.configure_sets(
            PreUpdate,
            (LiveReloadSystems::Poll, LiveReloadSystems::Dispatch).chain(),
        );
        let enabled = self
            .enabled
            .unwrap_or_else(|| std::env::var(ENABLE_VARIABLE).is_ok_and(|value| value == "1"));
        if !enabled {
            return;
        }
        match ProjectWatcher::new(&self.root) {
            Ok(watcher) => {
                steelgum::log::info(format_args!(
                    "Steelgum live reload follows {}",
                    self.root.display()
                ));
                app.insert_resource(LiveReload {
                    watcher,
                    interval: self.interval,
                    last_poll: None,
                })
                .add_systems(PreUpdate, poll.in_set(LiveReloadSystems::Poll));
            }
            // The game still runs from the data it loaded; the log says why edits will not appear.
            Err(error) => steelgum::log::error(format_args!(
                "Steelgum live reload is off: could not read {}: {}",
                self.root.display(),
                ErrorChain(&error)
            )),
        }
    }
}

fn add_messages(app: &mut App) {
    app.add_message::<DocumentReloaded>()
        .add_message::<SceneReloaded>()
        .add_message::<ReloadRejected>();
}

/// The running watcher. Present only while live reload is on.
#[derive(Resource)]
pub struct LiveReload {
    watcher: ProjectWatcher,
    interval: Duration,
    last_poll: Option<Duration>,
}

impl LiveReload {
    pub fn root(&self) -> &Path {
        self.watcher.root()
    }

    /// Follow a project-relative scene from its current content.
    pub fn watch_scene(&mut self, path: &Path) {
        self.watcher.watch_scene(path);
    }

    pub fn unwatch_scene(&mut self, path: &Path) {
        self.watcher.unwatch_scene(path);
    }
}

/// Polling, then turning document changes into typed messages, in `PreUpdate`.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LiveReloadSystems {
    Poll,
    Dispatch,
}

/// A registered document changed and passed its kind's checks.
#[derive(Message, Clone, Debug)]
pub struct DocumentReloaded {
    pub path: PathBuf,
    pub kind: String,
    pub value: Arc<Value>,
}

/// A followed scene changed and loads cleanly.
#[derive(Message, Clone, Debug)]
pub struct SceneReloaded {
    pub path: PathBuf,
    pub scene: Arc<Scene>,
}

/// A change the game must not apply, with the reason for the author.
#[derive(Message, Clone, Debug)]
pub struct ReloadRejected {
    pub path: PathBuf,
    pub reason: String,
}

/// A document of kind `T` changed, already upgraded, checked and typed.
#[derive(Message, Debug)]
pub struct Reloaded<T: EngineKind + Send + Sync + 'static> {
    pub path: PathBuf,
    pub document: Arc<T>,
}

/// How an engine system registers the hook that applies its reloaded data.
pub trait LiveReloadApp {
    /// Run `systems` in `Update` on frames when a document of kind `T`
    /// changed. They read [`Reloaded<T>`] messages.
    fn on_reload<T: EngineKind + Send + Sync + 'static, M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self;

    /// Run `systems` in `Update` on frames when a followed scene changed.
    /// They read [`SceneReloaded`] messages.
    fn on_scene_reload<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self;
}

impl LiveReloadApp for App {
    fn on_reload<T: EngineKind + Send + Sync + 'static, M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        add_messages(self);
        if !self
            .world()
            .contains_resource::<bevy::ecs::message::Messages<Reloaded<T>>>()
        {
            self.add_message::<Reloaded<T>>()
                .add_systems(PreUpdate, dispatch::<T>.in_set(LiveReloadSystems::Dispatch));
        }
        let systems: ScheduleConfigs<ScheduleSystem> = systems.run_if(on_message::<Reloaded<T>>);
        self.add_systems(Update, systems)
    }

    fn on_scene_reload<M>(
        &mut self,
        systems: impl IntoScheduleConfigs<ScheduleSystem, M>,
    ) -> &mut Self {
        add_messages(self);
        self.add_systems(Update, systems.run_if(on_message::<SceneReloaded>))
    }
}

fn poll(
    time: Res<Time<Real>>,
    mut live: ResMut<LiveReload>,
    mut documents: MessageWriter<DocumentReloaded>,
    mut scenes: MessageWriter<SceneReloaded>,
    mut rejected: MessageWriter<ReloadRejected>,
) {
    // Real time, so a paused game still picks up edits.
    let now = time.elapsed();
    if live
        .last_poll
        .is_some_and(|last| now.saturating_sub(last) < live.interval)
    {
        return;
    }
    live.last_poll = Some(now);
    for reload in live.watcher.poll() {
        match reload {
            Reload::Document { path, kind, value } => {
                steelgum::log::info(format_args!(
                    "Steelgum live reload: {} changed",
                    path.display()
                ));
                documents.write(DocumentReloaded {
                    path,
                    kind,
                    value: Arc::new(value),
                });
            }
            Reload::Scene { path, scene } => {
                steelgum::log::info(format_args!(
                    "Steelgum live reload: {} changed",
                    path.display()
                ));
                scenes.write(SceneReloaded {
                    path,
                    scene: Arc::new(scene),
                });
            }
            Reload::Rejected { path, reason } => {
                steelgum::log::warn(format_args!(
                    "Steelgum live reload kept the last valid {}: {reason}",
                    path.display()
                ));
                rejected.write(ReloadRejected { path, reason });
            }
        }
    }
}

/// Turn checked documents of kind `T` into typed messages.
fn dispatch<T: EngineKind + Send + Sync + 'static>(
    mut documents: MessageReader<DocumentReloaded>,
    mut typed: MessageWriter<Reloaded<T>>,
    mut rejected: MessageWriter<ReloadRejected>,
) {
    for changed in documents.read().filter(|changed| changed.kind == T::ID) {
        // The watcher already checked the value against T's schema, so this
        // only fails if the schema and the type disagree: a Steelgum defect.
        match serde_json::from_value::<T>(Value::clone(&changed.value)) {
            Ok(document) => {
                typed.write(Reloaded {
                    path: changed.path.clone(),
                    document: Arc::new(document),
                });
            }
            Err(error) => {
                let reason = format!(
                    "the checked document does not fit {}: {}",
                    T::ID,
                    ErrorChain(&error)
                );
                steelgum::log::error(format_args!(
                    "Steelgum live reload: {}: {reason}",
                    changed.path.display()
                ));
                rejected.write(ReloadRejected {
                    path: changed.path.clone(),
                    reason,
                });
            }
        }
    }
}

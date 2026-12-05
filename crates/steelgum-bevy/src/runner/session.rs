//! The project and scene a run uses, found once before the app is built.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::Resource;
use steelgum::playtest::scripted::PlaytestMode;
use steelgum::project::{MANIFEST_FILE, ProjectManifest};
use steelgum_platform::error_chain::ErrorChain;

/// The Steelgum project a game runs in: the folder with its `steelgum.json`.
#[derive(Clone, Debug)]
pub struct Project {
    pub root: PathBuf,
    pub manifest: Arc<ProjectManifest>,
}

impl Project {
    /// The working folder when it holds a `steelgum.json`, as when the
    /// editor or `steelgum_play` starts the game; otherwise the nearest
    /// folder above the game's Cargo manifest that holds one, as when the
    /// game is run with `cargo run` from elsewhere. `None` when neither
    /// does, such as an installed game started on its own.
    pub fn find(manifest_dir: &Path) -> Result<Option<Self>, String> {
        let working = std::env::current_dir().map_err(|error| {
            format!("Could not read the working folder: {}", ErrorChain(&error))
        })?;
        let candidates = std::iter::once(working.as_path()).chain(manifest_dir.ancestors());
        for folder in candidates {
            if !folder.join(MANIFEST_FILE).is_file() {
                continue;
            }
            let root = folder.canonicalize().map_err(|error| {
                format!(
                    "Could not open {}: {}",
                    folder.display(),
                    ErrorChain(&error)
                )
            })?;
            let manifest = ProjectManifest::discover(&root)
                .map_err(|error| ErrorChain(&error).to_string())?
                .ok_or_else(|| format!("{} disappeared while loading", root.display()))?;
            return Ok(Some(Self {
                root,
                manifest: Arc::new(manifest),
            }));
        }
        Ok(None)
    }

    /// The project's assets folder.
    pub fn assets(&self) -> PathBuf {
        self.root.join(
            self.manifest
                .assets
                .as_deref()
                .unwrap_or_else(|| Path::new("assets")),
        )
    }
}

/// How the game was started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    /// A person plays in a window.
    Play,
    /// Loaded without a window or renderer for one tick, to check it starts.
    Headless,
    /// A scripted route, headless, one fixed tick per frame. Its mode says
    /// whether asset files load.
    Playtest(PlaytestMode),
    /// Listed shots, one fixed tick per frame, saved as screenshots.
    Capture,
}

/// The scene a run starts in.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenePath {
    /// The file to load.
    pub file: PathBuf,
    /// The same file relative to the project, when it is inside one. Live
    /// reload, scene events and reports use this path.
    pub project_path: Option<PathBuf>,
}

impl ScenePath {
    /// A scene named on the command line, relative to the working folder.
    pub(crate) fn given(path: &Path, project: Option<&Project>) -> Result<Self, String> {
        let file = path.canonicalize().map_err(|error| {
            format!("Could not open {}: {}", path.display(), ErrorChain(&error))
        })?;
        let project_path = project
            .and_then(|project| file.strip_prefix(&project.root).ok())
            .map(Path::to_owned);
        Ok(Self { file, project_path })
    }

    /// A project-relative scene, as a route or the manifest names it.
    pub(crate) fn in_project(path: &Path, project: &Project) -> Result<Self, String> {
        let file = steelgum::project::resolve_project_path(&project.root, path)
            .map_err(|error| ErrorChain(&error).to_string())?;
        Ok(Self {
            file,
            project_path: Some(path.to_owned()),
        })
    }
}

/// Values of the game's own command-line options.
#[derive(Clone, Debug, Default, Resource)]
pub struct RunOptions(pub(crate) BTreeMap<String, Option<OsString>>);

impl RunOptions {
    /// Whether the option was given.
    pub fn is_set(&self, flag: &str) -> bool {
        self.0.contains_key(flag)
    }

    /// The value of an option that takes one.
    pub fn value(&self, flag: &str) -> Option<&OsStr> {
        self.0.get(flag).and_then(Option::as_deref)
    }
}

/// Everything about this run, for the game's plugin and systems.
#[derive(Clone, Debug, Resource)]
pub struct Session {
    pub(crate) project: Option<Project>,
    pub(crate) scene: Option<ScenePath>,
    pub(crate) mode: RunMode,
}

impl Session {
    pub fn project(&self) -> Option<&Project> {
        self.project.as_ref()
    }

    /// The scene to start in: `--scene`, the route's scene, or the
    /// project's starting scene. `None` outside a project without `--scene`.
    pub fn scene(&self) -> Option<&ScenePath> {
        self.scene.as_ref()
    }

    pub fn mode(&self) -> RunMode {
        self.mode
    }

    /// Captures and playtests drive the game themselves: they press its
    /// input actions and never grab the person's mouse.
    pub fn scripted(&self) -> bool {
        matches!(self.mode, RunMode::Playtest(_) | RunMode::Capture)
    }

    /// Whether the game's asset files load. In a rules-only playtest they
    /// do not: an asset handle stays loading for the whole run, so models,
    /// textures and sounds never appear. A game can skip its own visual
    /// setup when this is false.
    pub fn loads_assets(&self) -> bool {
        self.mode != RunMode::Playtest(PlaytestMode::Rules)
    }
}

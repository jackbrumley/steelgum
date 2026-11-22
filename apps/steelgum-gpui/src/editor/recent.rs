use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use super::Project;

const RECENT_LIMIT: usize = 8;
pub(super) const DEFAULT_SIDEBAR_WIDTH: f32 = 182.;

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct RecentProject {
    pub(super) worktree: PathBuf,
    scene: Option<PathBuf>,
    #[serde(default)]
    name: Option<String>,
}

impl RecentProject {
    pub(super) fn label(&self) -> String {
        self.name
            .clone()
            .unwrap_or_else(|| Project::name_for(&self.worktree, None))
    }

    pub(super) fn load(self) -> Result<super::LoadedProject> {
        super::LoadedProject::read(self.worktree, self.scene)
    }
}

#[derive(Default, Deserialize, Serialize)]
struct ProjectHistory {
    active: Option<RecentProject>,
    recent: Vec<RecentProject>,
}

impl ProjectHistory {
    fn read(directory: &Path) -> Result<Self> {
        if let Some(history) = read_json(&directory.join("projects.json"))? {
            return Ok(history);
        }
        let active: Option<RecentProject> = read_json(&directory.join("last-project.json"))?;
        Ok(Self {
            recent: active.iter().cloned().collect(),
            active,
        })
    }

    fn update(edit: impl FnOnce(&mut Self)) -> Result<()> {
        let Some(directory) = state_directory() else {
            return Ok(());
        };
        let mut history = Self::read(&directory)?;
        edit(&mut history);
        write_json(&directory.join("projects.json"), &history)
    }
}

impl Project {
    pub(crate) fn reopen() -> Result<Option<Self>> {
        let Some(directory) = state_directory() else {
            return Ok(None);
        };
        ProjectHistory::read(&directory)?
            .active
            .map(|entry| entry.load().map(super::LoadedProject::into_project))
            .transpose()
    }

    pub(crate) fn remember(&self) -> Result<()> {
        let Some((worktree, scene)) = &self.source else {
            return Ok(());
        };
        let entry = RecentProject {
            worktree: worktree.clone(),
            scene: self
                .manifest
                .as_ref()
                .is_none_or(|manifest| &manifest.scene != scene)
                .then(|| scene.clone()),
            name: Some(self.name.clone()),
        };
        ProjectHistory::update(|history| {
            history
                .recent
                .retain(|item| item.worktree != entry.worktree);
            history.recent.insert(0, entry.clone());
            history.recent.truncate(RECENT_LIMIT);
            history.active = Some(entry);
        })
    }
}

pub(super) fn recent_projects() -> Result<Vec<RecentProject>> {
    state_directory().map_or_else(
        || Ok(Vec::new()),
        |directory| Ok(ProjectHistory::read(&directory)?.recent),
    )
}

pub(super) fn forget_active_project() -> Result<()> {
    ProjectHistory::update(|history| history.active = None)
}

pub(super) fn read_sidebar_width(file: &str, default: f32) -> (f32, Option<String>) {
    let Some(directory) = state_directory() else {
        return (default, None);
    };
    match read_json::<f32>(&directory.join(file)) {
        Ok(width) => (
            width
                .filter(|width| width.is_finite() && *width > 0.)
                .unwrap_or(default),
            None,
        ),
        Err(error) => (
            default,
            Some(format!("Could not read the saved sidebar width: {error:#}")),
        ),
    }
}

pub(super) fn write_sidebar_width(file: &str, width: f32) -> Result<()> {
    if let Some(directory) = state_directory() {
        write_json(&directory.join(file), &width)?;
    }
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .with_context(|| format!("Could not parse {}", path.display()))
            .map(Some),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Could not read {}", path.display())),
    }
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let directory = path.parent().context("Steelgum state file has no parent")?;
    std::fs::create_dir_all(directory)?;
    let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer(temporary.as_file_mut(), value)?;
    temporary.write_all(b"\n")?;
    temporary.persist(path)?;
    Ok(())
}

pub(crate) fn state_directory() -> Option<PathBuf> {
    let override_directory = std::env::var_os("STEELGUM_STATE_DIR").map(PathBuf::from);
    #[cfg(windows)]
    let directory = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let directory = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")));
    override_directory.or_else(|| directory.map(|directory| directory.join("steelgum")))
}

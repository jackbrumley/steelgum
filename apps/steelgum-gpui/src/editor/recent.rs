use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result};
use serde::{Deserialize, Serialize};

use super::Project;
use steelgum::error_chain::ErrorChain;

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

/// A project the editor could not open, kept for the window state agents read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub(crate) struct ProjectLoadError {
    pub(crate) path: PathBuf,
    pub(crate) message: String,
}

/// The result of reopening the last project at startup.
#[derive(Default)]
pub(crate) struct Reopened {
    /// The last project, or the next recent one that loads when it failed.
    pub(crate) project: Option<Project>,
    /// Why the last project could not be reopened.
    pub(crate) failure: Option<ProjectLoadError>,
    /// Recent projects tried after it that also failed to load.
    pub(crate) skipped: Vec<ProjectLoadError>,
}

impl Reopened {
    /// The notice to show when the last project failed, naming what opened instead.
    pub(crate) fn notice(&self) -> Option<String> {
        let failure = self.failure.as_ref()?;
        let instead = self.project.as_ref().map_or_else(
            || "Opened the example instead.".to_owned(),
            |project| format!("Opened {} instead.", project.name),
        );
        let mut notice = format!(
            "Could not reopen the last project {}: {} {instead}",
            failure.path.display(),
            failure.message
        );
        for skipped in &self.skipped {
            notice.push_str(&format!(
                " Skipped {}: {}.",
                skipped.path.display(),
                skipped.message
            ));
        }
        Some(notice)
    }
}

#[derive(Default, Deserialize, Serialize)]
struct ProjectHistory {
    active: Option<RecentProject>,
    recent: Vec<RecentProject>,
}

impl ProjectHistory {
    /// The saved history without recent projects whose folder is gone. The
    /// active entry stays, so a failed reopen can name it.
    fn read(directory: &Path) -> Result<Self> {
        let mut history = match read_json(&directory.join("projects.json"))? {
            Some(history) => history,
            None => {
                let active: Option<RecentProject> =
                    read_json(&directory.join("last-project.json"))?;
                Self {
                    recent: active.iter().cloned().collect(),
                    active,
                }
            }
        };
        history.recent.retain(|entry| entry.worktree.is_dir());
        Ok(history)
    }

    /// Load the active project, or when it fails, the next recent project
    /// that loads. Returns what loaded and every project that failed, in the
    /// order tried, so the active project's failure comes first.
    fn reopen<T>(
        &self,
        mut load: impl FnMut(&RecentProject) -> Result<T>,
    ) -> (Option<T>, Vec<ProjectLoadError>) {
        let Some(active) = &self.active else {
            return (None, Vec::new());
        };
        let candidates = std::iter::once(active).chain(
            self.recent
                .iter()
                .filter(|entry| entry.worktree != active.worktree),
        );
        let mut failures = Vec::new();
        for entry in candidates {
            match load(entry) {
                Ok(loaded) => return (Some(loaded), failures),
                Err(error) => failures.push(ProjectLoadError {
                    path: entry.worktree.clone(),
                    message: ErrorChain(error.as_ref()).to_string(),
                }),
            }
        }
        (None, failures)
    }

    fn update(edit: impl FnOnce(&mut Self)) -> Result<()> {
        let Some(directory) = crate::user_dirs::state() else {
            return Ok(());
        };
        let mut history = Self::read(&directory)?;
        edit(&mut history);
        write_json(&directory.join("projects.json"), &history)
    }
}

impl Project {
    /// Reopen the last project. When it fails, open the next recent project
    /// that loads and remember it, or forget a last project whose folder is gone.
    pub(crate) fn reopen() -> Result<Reopened> {
        let Some(directory) = crate::user_dirs::state() else {
            return Ok(Reopened::default());
        };
        let (project, mut failures) = ProjectHistory::read(&directory)?
            .reopen(|entry| entry.clone().load().map(super::LoadedProject::into_project));
        let failure = (!failures.is_empty()).then(|| failures.remove(0));
        if let Some(failure) = &failure {
            match &project {
                Some(project) => project.remember()?,
                None if !failure.path.is_dir() => forget_active_project()?,
                None => {}
            }
        }
        Ok(Reopened {
            project,
            failure,
            skipped: failures,
        })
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
    crate::user_dirs::state().map_or_else(
        || Ok(Vec::new()),
        |directory| Ok(ProjectHistory::read(&directory)?.recent),
    )
}

pub(super) fn forget_active_project() -> Result<()> {
    ProjectHistory::update(|history| history.active = None)
}

pub(super) fn read_sidebar_width(file: &str, default: f32) -> (f32, Option<String>) {
    let Some(directory) = crate::user_dirs::state() else {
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
            Some(format!(
                "Could not read the saved sidebar width: {}",
                ErrorChain(error.as_ref())
            )),
        ),
    }
}

pub(super) fn write_sidebar_width(file: &str, width: f32) -> Result<()> {
    if let Some(directory) = crate::user_dirs::state() {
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

#[cfg(test)]
mod tests {
    use anyhow::bail;

    use super::*;

    fn entry(worktree: &Path) -> RecentProject {
        RecentProject {
            worktree: worktree.to_owned(),
            scene: None,
            name: None,
        }
    }

    #[test]
    fn reading_drops_recent_projects_whose_folder_is_gone() -> Result<()> {
        let state = tempfile::tempdir()?;
        let kept = tempfile::tempdir()?;
        let gone = state.path().join("deleted-project");
        let history = ProjectHistory {
            active: Some(entry(&gone)),
            recent: vec![entry(&gone), entry(kept.path())],
        };
        write_json(&state.path().join("projects.json"), &history)?;
        let read = ProjectHistory::read(state.path())?;
        let recent: Vec<_> = read
            .recent
            .iter()
            .map(|item| item.worktree.clone())
            .collect();
        assert_eq!(recent, [kept.path().to_owned()]);
        assert_eq!(read.active.map(|item| item.worktree), Some(gone));
        Ok(())
    }

    #[test]
    fn a_failed_reopen_falls_back_to_the_next_recent_project_and_names_the_failure() {
        let [last, broken, next] = ["/last", "/broken", "/next"].map(Path::new);
        let history = ProjectHistory {
            active: Some(entry(last)),
            recent: [last, broken, next].map(entry).to_vec(),
        };
        let mut tried = Vec::new();
        let (loaded, failures) = history.reopen(|item| {
            tried.push(item.worktree.clone());
            if item.worktree == next {
                Ok(item.worktree.clone())
            } else {
                bail!("No such file or directory")
            }
        });
        assert_eq!(tried, [last, broken, next]);
        assert_eq!(loaded.as_deref(), Some(next));
        let failed = |path: &Path| ProjectLoadError {
            path: path.to_owned(),
            message: "No such file or directory".to_owned(),
        };
        assert_eq!(failures, [failed(last), failed(broken)]);

        let (loaded, failures) = history.reopen(|item| Ok(item.worktree.clone()));
        assert_eq!(loaded.as_deref(), Some(last));
        assert!(failures.is_empty());
        let closed = ProjectHistory {
            active: None,
            recent: vec![entry(next)],
        };
        let (loaded, failures) = closed.reopen(|item| Ok(item.worktree.clone()));
        assert!(loaded.is_none() && failures.is_empty());
    }
}

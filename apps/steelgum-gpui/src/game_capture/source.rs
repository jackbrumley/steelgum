//! Which checkout a capture builds: the project's own, or another Git
//! worktree of the same project, so other agents' uncommitted work in the
//! shared checkout cannot break the build.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail, ensure};
use steelgum::dependencies::{DependencyId, needs_setup};
use steelgum::project::ProjectManifest;

/// The folder to build and run: `worktree` when given, otherwise the project.
///
/// A worktree must be an absolute path to the same project in another Git
/// worktree of the same repository, at the same place inside it.
pub(super) fn build_worktree(project: &Path, worktree: Option<&Path>) -> Result<PathBuf> {
    let Some(worktree) = worktree else {
        return Ok(project.to_owned());
    };
    ensure!(
        worktree.is_absolute(),
        "worktree must be an absolute path, not {}",
        worktree.display()
    );
    let worktree = worktree
        .canonicalize()
        .with_context(|| format!("Could not open worktree {}", worktree.display()))?;
    ensure!(
        ProjectManifest::discover(&worktree)?.is_some(),
        "{} has no steelgum.json",
        worktree.display()
    );
    let (repository, place) = git_location(project)?;
    let (other_repository, other_place) = git_location(&worktree)?;
    if repository != other_repository || place != other_place {
        bail!(
            "{} is not a Git worktree of this project. Create one with `git worktree add PATH COMMIT` in {}.",
            worktree.display(),
            project.display()
        );
    }
    Ok(worktree)
}

/// The repository's shared Git folder and the folder's place inside its worktree.
fn git_location(folder: &Path) -> Result<(PathBuf, String)> {
    let output = Command::new("git")
        .current_dir(folder)
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
            "--show-prefix",
        ])
        .output()
        .map_err(|error| needs_setup(DependencyId::Git, error))
        .context("Could not find the project's Git repository")?;
    ensure!(
        output.status.success(),
        "{} is not in a Git repository: {}",
        folder.display(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let text = String::from_utf8(output.stdout).context("Git printed a path that is not UTF-8")?;
    let mut lines = text.lines();
    let common = lines.next().context("Git printed no repository folder")?;
    // At the worktree's top, Git prints an empty prefix line.
    let prefix = lines.next().context("Git printed no worktree prefix")?;
    let common = Path::new(common)
        .canonicalize()
        .with_context(|| format!("Could not open Git folder {common}"))?;
    Ok((common, prefix.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(folder: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(folder)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }

    const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null}"#;

    #[test]
    fn accepts_a_worktree_of_the_same_project_only() {
        let folder = tempfile::tempdir().unwrap();
        let project = folder.path().join("game");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("steelgum.json"), MANIFEST).unwrap();
        git(&project, &["init", "-q"]);
        git(&project, &["add", "steelgum.json"]);
        git(
            &project,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "init",
            ],
        );
        let other = folder.path().join("game-review");
        git(
            &project,
            &["worktree", "add", "-q", other.to_str().unwrap()],
        );
        let project = project.canonicalize().unwrap();
        assert_eq!(build_worktree(&project, None).unwrap(), project);
        assert_eq!(
            build_worktree(&project, Some(&other)).unwrap(),
            other.canonicalize().unwrap()
        );

        let stranger = folder.path().join("stranger");
        std::fs::create_dir_all(&stranger).unwrap();
        std::fs::write(stranger.join("steelgum.json"), MANIFEST).unwrap();
        git(&stranger, &["init", "-q"]);
        let error = build_worktree(&project, Some(&stranger))
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("not a Git worktree of this project"),
            "{error}"
        );
    }
}

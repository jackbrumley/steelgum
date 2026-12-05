use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::json;
use steelgum::Scene;
use steelgum::dependencies::{DependencyId, needs_setup};
use steelgum::project::{BundledRunner, MANIFEST_FILE, ProjectManifest};

use super::LoadedProject;
use steelgum_platform::error_chain::ErrorChain;

const SCENE: &str = "scenes/room.json";

pub(super) fn folder_name(name: &str) -> Result<String> {
    let folder = name
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let upper = folder.to_ascii_uppercase();
    ensure!(
        !folder.is_empty()
            && folder.len() <= 120
            && !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !(upper.len() == 4
                && (upper.starts_with("COM") || upper.starts_with("LPT"))
                && upper.as_bytes()[3].is_ascii_digit()),
        "Choose a name that produces a valid project folder.",
    );
    Ok(folder)
}

pub(super) fn create(parent: PathBuf, name: &str) -> Result<LoadedProject> {
    let name = name.trim();
    let directory = folder_name(name)?;
    let destination = parent.join(&directory);
    let stage = tempfile::tempdir_in(&parent)
        .with_context(|| format!("Could not prepare a new project in {}", parent.display()))?;
    let root = stage.path();
    Scene::from_json(crate::DEMO)?;
    fs::create_dir(root.join("scenes"))?;
    fs::create_dir(root.join("assets"))?;
    fs::write(root.join(SCENE), crate::DEMO)?;
    fs::write(root.join("assets/.gitkeep"), "")?;
    fs::write(root.join(".gitattributes"), "* text=auto eol=lf\n")?;
    fs::write(
        root.join(MANIFEST_FILE),
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "version": 1, "name": name, "scene": SCENE, "assets": "assets",
                "bundled_runner": BundledRunner::DoorGame,
            }))?
        ),
    )?;
    ProjectManifest::discover(root)?;
    git(root, &["init", "--template="])?;
    git(
        root,
        &[
            "add",
            "--",
            MANIFEST_FILE,
            SCENE,
            "assets/.gitkeep",
            ".gitattributes",
        ],
    )?;
    git(
        root,
        &[
            "-c",
            "user.name=Steelgum Starter",
            "-c",
            "user.email=starter@steelgum.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--no-verify",
            "-m",
            "Initial Door Game project",
        ],
    )?;

    let mut project = LoadedProject::read(root.to_owned(), None)?;
    // Reserve the requested name exclusively before copying out of the
    // staging directory. A competing create can never overwrite a project.
    fs::create_dir(&destination)
        .with_context(|| format!("Could not create {}", destination.display()))?;
    let mut moved = Vec::new();
    for entry in [".git", ".gitattributes", MANIFEST_FILE, "scenes", "assets"] {
        if let Err(error) = fs::rename(root.join(entry), destination.join(entry)) {
            for entry in moved {
                if let Err(rollback) = fs::rename(destination.join(entry), root.join(entry)) {
                    bail!(
                        "Could not finish {}: {}. Could not roll back {entry}: {}",
                        destination.display(),
                        ErrorChain(&error),
                        ErrorChain(&rollback)
                    );
                }
            }
            fs::remove_dir(&destination)
                .context("Could not remove the empty project folder after creation failed")?;
            return Err(error)
                .with_context(|| format!("Could not finish {}", destination.display()));
        }
        moved.push(entry);
    }
    project.repo = destination.canonicalize()?;
    Ok(project)
}

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|error| needs_setup(DependencyId::Git, error))
        .context("Could not prepare the new project")?;
    ensure!(
        output.status.success(),
        "Git could not prepare the project: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starter_opens_with_a_clean_baseline_and_preserves_existing_folders() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let project = create(parent.path().to_owned(), "Signal Room")?;
        assert_eq!(project.repo.file_name().unwrap(), "Signal-Room");
        assert!(project.review.base_revision().is_some());
        assert!(project.review.changes().is_empty());
        assert!(project.repo.join("assets").is_dir());
        assert!(matches!(
            project.manifest.unwrap().bundled_runner,
            Some(BundledRunner::DoorGame)
        ));
        assert!(create(parent.path().to_owned(), "Signal Room").is_err());
        assert!(project.repo.join(MANIFEST_FILE).is_file());
        Ok(())
    }
}

//! Which Steelgum checkout a game builds against.
//!
//! Games depend on Steelgum through relative path dependencies, so the
//! checkout a game builds with depends on where it sits on disk. When that is
//! not the checkout running the check, the compatibility step and the Cargo
//! steps test two different engines, and the step fails.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;
use serde_json::Value;

/// The engine checkout doing the check, as Git describes it.
#[derive(Debug, Serialize)]
pub struct EngineCheckout {
    pub root: PathBuf,
    pub commit: Option<String>,
    pub branch: Option<String>,
    pub uncommitted_changes: bool,
    /// Why Git could not describe the checkout, when it could not.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub git_error: Option<String>,
}

impl EngineCheckout {
    pub fn read(root: &Path) -> Self {
        let root = root.canonicalize().unwrap_or_else(|_| root.to_owned());
        let git = |args: &[&str]| -> Result<String, String> {
            let output = Command::new("git")
                .current_dir(&root)
                .args(args)
                .output()
                .map_err(|error| format!("could not run git: {error}"))?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
            }
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
        };
        let described = git(&["rev-parse", "HEAD"]).and_then(|commit| {
            let branch = git(&["rev-parse", "--abbrev-ref", "HEAD"])?;
            let status = git(&["status", "--porcelain", "--untracked-files=no"])?;
            Ok((commit, branch, !status.is_empty()))
        });
        match described {
            Ok((commit, branch, uncommitted_changes)) => Self {
                root,
                commit: Some(commit),
                branch: Some(branch),
                uncommitted_changes,
                git_error: None,
            },
            Err(error) => Self {
                root,
                commit: None,
                branch: None,
                uncommitted_changes: false,
                git_error: Some(error),
            },
        }
    }

    /// For example `dev at 1a2b3c4d, with uncommitted changes`.
    pub fn describe(&self) -> String {
        match (&self.branch, &self.commit) {
            (Some(branch), Some(commit)) => format!(
                "{branch} at {}{}",
                &commit[..commit.len().min(10)],
                if self.uncommitted_changes {
                    ", with uncommitted changes"
                } else {
                    ""
                }
            ),
            _ => format!(
                "unknown revision ({})",
                self.git_error.as_deref().unwrap_or("not a Git checkout")
            ),
        }
    }
}

/// Check that every `steelgum*` path dependency of the game's workspace
/// members resolves inside `engine.root`.
pub(super) fn check(game: &Path, engine: &EngineCheckout) -> (bool, String) {
    let dependencies = match path_dependencies(game) {
        Ok(dependencies) => dependencies,
        Err(error) => return (false, error),
    };
    if dependencies.is_empty() {
        return (
            false,
            "the game has no steelgum path dependency, so it does not build against a checkout"
                .into(),
        );
    }
    let mut outside = Vec::new();
    for (name, path) in &dependencies {
        let resolved = path.canonicalize().unwrap_or_else(|_| path.clone());
        if !resolved.starts_with(&engine.root) {
            outside.push(format!("{name} from {}", resolved.display()));
        }
    }
    let names = dependencies
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    if outside.is_empty() {
        (
            true,
            format!(
                "{names} build from {} ({})",
                engine.root.display(),
                engine.describe()
            ),
        )
    } else {
        (
            false,
            format!(
                "the game builds {}, not this checkout {} ({}). Run verify-game from the checkout the game builds against",
                outside.join(", "),
                engine.root.display(),
                engine.describe()
            ),
        )
    }
}

/// `(name, path)` of each distinct `steelgum` or `steelgum-*` path dependency.
fn path_dependencies(game: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let output = Command::new("cargo")
        .current_dir(game)
        .env_remove("RUSTUP_TOOLCHAIN")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .map_err(|error| format!("could not run cargo metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let metadata: Value = serde_json::from_slice(&output.stdout)
        .map_err(|error| format!("could not read cargo metadata: {error}"))?;
    Ok(steelgum_paths(&metadata))
}

fn steelgum_paths(metadata: &Value) -> Vec<(String, PathBuf)> {
    let mut found: Vec<(String, PathBuf)> = metadata["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|package| package["dependencies"].as_array().into_iter().flatten())
        .filter_map(|dependency| {
            let name = dependency["name"].as_str()?;
            let path = dependency["path"].as_str()?;
            (name == "steelgum" || name.starts_with("steelgum-"))
                .then(|| (name.to_owned(), PathBuf::from(path)))
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_steelgum_path_dependencies_only() {
        let metadata = serde_json::json!({"packages": [{"dependencies": [
            {"name": "steelgum", "path": "/engine/crates/steelgum"},
            {"name": "steelgum-bevy", "path": "/engine/crates/steelgum-bevy"},
            {"name": "serde"},
            {"name": "other", "path": "/elsewhere"},
        ]}, {"dependencies": [
            {"name": "steelgum", "path": "/engine/crates/steelgum"},
        ]}]});
        assert_eq!(
            steelgum_paths(&metadata),
            [
                (
                    "steelgum".to_owned(),
                    PathBuf::from("/engine/crates/steelgum")
                ),
                (
                    "steelgum-bevy".to_owned(),
                    PathBuf::from("/engine/crates/steelgum-bevy")
                ),
            ]
        );
    }
}

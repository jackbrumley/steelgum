//! The real [`Git`] and [`Checks`] for a landing session.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use super::conflicts::{ConflictReport, unmerged_files};
use super::flow::{Checks, Failure, Git, MainCheckout, Rebase, VerifyRun};
use super::game_advance::{self, GameAdvance};
use super::game_audit::{self, GameAudit};
use super::session::{Session, folder_name, git_output};

const REMOTE: &str = "origin";
const DESKTOP_APP: &str = "apps/steelgum-gpui";
/// Python's program name: Windows installers name it `python`.
pub const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

pub struct Repository<'session> {
    pub session: &'session Session<'session>,
}

impl Repository<'_> {
    fn main(&self, arguments: &[&str]) -> Result<String, Failure> {
        git_output(&self.session.main, arguments)
    }

    fn succeeds(&self, directory: &Path, arguments: &[&str]) -> Result<bool, Failure> {
        Ok(Command::new("git")
            .args(arguments)
            .current_dir(directory)
            .output()?
            .status
            .success())
    }
}

impl Git for Repository<'_> {
    fn main_checkout(&mut self) -> Result<MainCheckout, Failure> {
        let branch = self.main(&["branch", "--show-current"])?;
        let status = self.main(&["status", "--porcelain=v1", "--untracked-files=no"])?;
        Ok(MainCheckout {
            branch: (!branch.is_empty()).then_some(branch),
            // Whole porcelain lines: the status letters say what changed.
            changed: status.lines().map(str::to_owned).collect(),
        })
    }

    fn fetch(&mut self) -> Result<Option<String>, Failure> {
        if !self
            .main(&["remote"])?
            .lines()
            .any(|remote| remote == REMOTE)
        {
            steelgum_platform::log::warn(format!(
                "No {REMOTE} remote: landing on the local dev only."
            ));
            return Ok(None);
        }
        // Concurrent fetches into one repository collide on Git's ref
        // locks, so they take turns.
        let _fetching = self.session.fetch_lock()?;
        self.main(&["fetch", "--quiet", REMOTE])?;
        self.commit(&format!("{REMOTE}/dev"))
    }

    fn commit(&mut self, revision: &str) -> Result<Option<String>, Failure> {
        let object = format!("{revision}^{{commit}}");
        if !self.succeeds(
            &self.session.main,
            &["rev-parse", "--verify", "--quiet", &object],
        )? {
            return Ok(None);
        }
        Ok(Some(self.main(&["rev-parse", &object])?))
    }

    fn is_ancestor(&mut self, ancestor: &str, descendant: &str) -> Result<bool, Failure> {
        self.succeeds(
            &self.session.main,
            &["merge-base", "--is-ancestor", ancestor, descendant],
        )
    }

    fn rebase(&mut self, tip: &str, onto: &str) -> Result<Rebase, Failure> {
        self.session.add_worktree(tip)?;
        let worktree = &self.session.workspace.steelgum.path;
        if self.succeeds(worktree, &["rebase", "--quiet", onto])? {
            return Ok(Rebase::Clean {
                tip: git_output(worktree, &["rev-parse", "HEAD"])?,
            });
        }
        let status = git_output(worktree, &["status", "--porcelain=v1", "-z"])?;
        let commit = git_output(worktree, &["log", "-1", "--format=%h %s", "REBASE_HEAD"])?;
        let files = unmerged_files(&status);
        git_output(worktree, &["rebase", "--abort"])?;
        if files.is_empty() {
            return Err(
                format!("The rebase onto dev stopped at {commit} without a conflict").into(),
            );
        }
        Ok(Rebase::Conflict(ConflictReport { commit, files }))
    }

    fn commits(&mut self, base: &str, tip: &str) -> Result<Vec<String>, Failure> {
        let range = format!("{base}..{tip}");
        let log = self.main(&["log", "--reverse", "--format=%h %s", &range])?;
        Ok(log.lines().map(str::to_owned).collect())
    }

    fn fast_forward_dev(&mut self, to: &str) -> Result<(), Failure> {
        self.main(&["merge", "--ff-only", "--quiet", to])?;
        Ok(())
    }

    fn push_dev(&mut self) -> Result<(), Failure> {
        self.main(&["push", REMOTE, "dev"])?;
        Ok(())
    }

    fn advance_games(&mut self) -> Result<Vec<GameAdvance>, Failure> {
        Ok(self
            .session
            .workspace
            .games
            .iter()
            .filter(|game| game.checkout.advances())
            .map(|game| game_advance::advance(&game.checkout))
            .collect())
    }

    fn push_games(&mut self, games: Vec<GameAdvance>) -> Result<Vec<GameAdvance>, Failure> {
        games
            .into_iter()
            .map(|advance| {
                let checkout = self
                    .session
                    .workspace
                    .games
                    .iter()
                    .find(|game| game.checkout.game.folder == advance.folder)
                    .ok_or_else(|| format!("{} is not a game in this landing", advance.folder))?;
                Ok(game_advance::push(&checkout.checkout, advance))
            })
            .collect()
    }
}

pub struct Verifier<'session> {
    pub session: &'session Session<'session>,
    pub branch: String,
}

impl Checks for Verifier<'_> {
    fn audit_games(&mut self) -> Result<Vec<GameAudit>, Failure> {
        let candidate = &self.session.workspace.steelgum.path;
        self.session
            .workspace
            .games
            .iter()
            .map(|game| game_audit::audit(candidate, &game.checkout, &game.worktree.path))
            .collect()
    }

    fn verify(&mut self, tip: &str) -> Result<VerifyRun, Failure> {
        let log = log_path(&self.branch, tip)?;
        steelgum_platform::log::info(format!(
            "Verifying {} in {}…",
            short(tip),
            self.session.workspace.steelgum.path.display()
        ));
        let python = PYTHON;
        let mut command = Command::new(python);
        for (name, _) in std::env::vars_os() {
            if is_cargo_run_variable(&name.to_string_lossy()) {
                command.env_remove(name);
            }
        }
        // The candidate is built once and thrown away, so incremental
        // data would only fill the disk. Developer builds keep it.
        command.env("CARGO_INCREMENTAL", "0");
        command.args(["scripts/verify.py", "--log"]).arg(&log);
        // verify.py runs `cargo dev verify-game` for each paired game inside
        // its slot, from the candidate, so the games build against it.
        for game in self.session.workspace.game_paths() {
            command.arg("--game").arg(game);
        }
        let status = command
            .current_dir(&self.session.workspace.steelgum.path)
            .status()
            .map_err(|error| {
                format!(
                    "Could not start {python} for scripts/verify.py: {}",
                    steelgum_platform::error_chain::ErrorChain(&error)
                )
            })?;
        Ok(VerifyRun {
            passed: status.success(),
            log,
        })
    }

    fn build(&mut self) -> Result<bool, Failure> {
        steelgum_platform::log::info(format!(
            "Building the desktop app in {}…",
            self.session.main.display()
        ));
        Ok(crate::build(&self.session.main.join(DESKTOP_APP))?.is_some())
    }
}

/// Variables `cargo run` sets for this binary's own package. Passed on, they
/// describe steelgum-dev to the checks' Cargo commands; cargo-machete, for
/// one, then scans the wrong folder.
fn is_cargo_run_variable(name: &str) -> bool {
    name.starts_with("CARGO_PKG_")
        || name.starts_with("CARGO_MANIFEST_")
        || matches!(
            name,
            "CARGO_CRATE_NAME" | "CARGO_BIN_NAME" | "CARGO_PRIMARY_PACKAGE"
        )
}

/// A log path no other run uses: the branch, the commit, the time and this process.
fn log_path(branch: &str, tip: &str) -> Result<PathBuf, Failure> {
    let seconds = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let name = format!(
        "{}-{}-{seconds}-{}.log",
        folder_name(branch),
        short(tip),
        std::process::id()
    );
    Ok(std::env::temp_dir().join("steelgum-land").join(name))
}

pub fn short(commit: &str) -> &str {
    // Commit ids are ASCII hexadecimal, so any length is a character boundary.
    &commit[..commit.len().min(12)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_only_the_variables_cargo_run_adds() {
        for name in [
            "CARGO_PKG_NAME",
            "CARGO_MANIFEST_DIR",
            "CARGO_CRATE_NAME",
            "CARGO_BIN_NAME",
        ] {
            assert!(is_cargo_run_variable(name), "{name}");
        }
        for name in [
            "CARGO",
            "CARGO_HOME",
            "CARGO_TARGET_DIR",
            "CARGO_BUILD_JOBS",
            "PATH",
        ] {
            assert!(!is_cargo_run_variable(name), "{name}");
        }
    }

    #[test]
    fn log_names_are_safe_and_distinct_per_branch() {
        let log = log_path("agent/fix:doors", "0123456789abcdef").unwrap();
        let name = log.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("agent_fix_doors-0123456789ab-"), "{name}");
        assert!(name.ends_with(&format!("-{}.log", std::process::id())));
    }
}

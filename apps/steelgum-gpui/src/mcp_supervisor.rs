//! `steelgum --mcp`: a long-lived supervisor in front of the MCP server.
//!
//! The coding agent starts the supervisor once and keeps it for the whole
//! session. The supervisor runs the real server as a worker process and
//! relays JSON-RPC lines. When the worker's binary is rebuilt, it starts a
//! new worker once the old one is idle, replays the session's initialize
//! request and tells the agent its tool list changed. The `steelgum_server`
//! tool reports the worker's build and project folder, and can switch the
//! build to another Steelgum worktree's or the project to another folder,
//! such as a game worktree, for the rest of the session.

mod process;
mod relay;
mod server_tool;
mod watch;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};

use server_tool::Engine;

/// Set on a worker, so the same binary serves MCP directly. Older builds
/// ignore it and serve `--mcp` directly anyway.
const WORKER_ENV: &str = "STEELGUM_MCP_WORKER";
/// The process ID of the coding agent that started the supervisor, given to
/// the worker, whose own parent is the supervisor.
pub(crate) const CLIENT_PID_ENV: &str = "STEELGUM_MCP_CLIENT_PID";
const USAGE: &str = "Usage: steelgum --mcp [--project PATH] [--engine-worktree PATH]";

/// The Git commit this binary was built from, recorded by build.rs.
const BUILD_COMMIT: Option<&str> = option_env!("STEELGUM_GIT_COMMIT");

struct Options {
    project: Option<PathBuf>,
    engine: Option<Engine>,
}

pub(crate) fn run(arguments: &[OsString]) -> Result<()> {
    let options = parse(arguments)?;
    if std::env::var_os(WORKER_ENV).is_some_and(|value| value == "1") {
        ensure!(
            options.engine.is_none(),
            "--engine-worktree belongs to the MCP supervisor, not its worker"
        );
        return crate::live_bridge::run_mcp(options.project);
    }
    process::supervise(options)
}

fn parse(arguments: &[OsString]) -> Result<Options> {
    let mut options = Options {
        project: None,
        engine: None,
    };
    let mut arguments = arguments.iter();
    while let Some(flag) = arguments.next() {
        let value = arguments.next().map(PathBuf::from);
        match (flag.to_str(), value) {
            (Some("--project"), Some(project)) if options.project.is_none() => {
                options.project = Some(project);
            }
            (Some("--engine-worktree"), Some(worktree)) if options.engine.is_none() => {
                let worktree = worktree.canonicalize().with_context(|| {
                    format!("Could not find the engine worktree {}", worktree.display())
                })?;
                // Fail at startup rather than on the first tool call.
                worktree_binary(&worktree)?;
                options.engine = Some(Engine::Worktree(worktree));
            }
            _ => bail!(USAGE),
        }
    }
    Ok(options)
}

/// The debug build of a Steelgum worktree, which `cargo dev` produces.
fn worktree_binary(worktree: &Path) -> Result<PathBuf> {
    let app = worktree.join("apps/steelgum-gpui");
    ensure!(
        app.join("Cargo.toml").is_file(),
        "{} is not a Steelgum worktree: it has no apps/steelgum-gpui/Cargo.toml",
        worktree.display()
    );
    let binary = app
        .join("target/debug")
        .join(format!("steelgum-gpui{}", std::env::consts::EXE_SUFFIX));
    ensure!(
        binary.is_file(),
        "{} has no build at {}. Run `cargo dev --build-only` in that worktree first.",
        worktree.display(),
        binary.display()
    );
    Ok(binary)
}

/// The tool the supervisor answers itself, for the capability coverage test.
#[cfg(test)]
pub(crate) fn server_tool_definition() -> Value {
    server_tool::definition()
}

/// What a worker reports about its build in its initialize reply's `_meta`.
pub(crate) fn build_meta() -> Value {
    json!({
        relay::BUILD_META: {
            "commit": BUILD_COMMIT,
            "live_window_protocol": crate::live_bridge::WINDOW_PROTOCOL,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    /// A folder laid out like a built Steelgum worktree.
    fn built_worktree() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("apps/steelgum-gpui");
        std::fs::create_dir_all(app.join("target/debug")).unwrap();
        std::fs::write(app.join("Cargo.toml"), "").unwrap();
        let binary = format!("steelgum-gpui{}", std::env::consts::EXE_SUFFIX);
        std::fs::write(app.join("target/debug").join(binary), "build").unwrap();
        folder
    }

    #[test]
    fn parses_the_project_and_engine_worktree_in_either_order() {
        let folder = built_worktree();
        let worktree = folder.path().to_str().unwrap();
        for list in [
            ["--project", "game", "--engine-worktree", worktree],
            ["--engine-worktree", worktree, "--project", "game"],
        ] {
            let options = parse(&arguments(&list)).unwrap();
            assert_eq!(options.project, Some(PathBuf::from("game")));
            assert!(matches!(options.engine, Some(Engine::Worktree(_))));
        }
    }

    #[test]
    fn rejects_unknown_repeated_or_missing_values() {
        for list in [
            &["--project"][..],
            &["--project", "a", "--project", "b"],
            &["--worktree", "a"],
        ] {
            assert!(parse(&arguments(list)).is_err(), "{list:?}");
        }
        assert!(parse(&[]).unwrap().project.is_none());
    }

    #[test]
    fn rejects_a_folder_that_is_not_a_steelgum_worktree() {
        let folder = tempfile::tempdir().unwrap();
        let error = worktree_binary(folder.path()).unwrap_err().to_string();
        assert!(error.contains("not a Steelgum worktree"), "{error}");
        std::fs::create_dir_all(folder.path().join("apps/steelgum-gpui")).unwrap();
        std::fs::write(folder.path().join("apps/steelgum-gpui/Cargo.toml"), "").unwrap();
        let error = worktree_binary(folder.path()).unwrap_err().to_string();
        assert!(error.contains("cargo dev --build-only"), "{error}");
    }
}

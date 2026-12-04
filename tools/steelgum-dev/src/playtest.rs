//! `cargo dev --playtest`: run one playtest route without the desktop app.
//!
//! It calls the same Steelgum operation as **Build Game → Playtests** and the
//! `steelgum_run_playtest` MCP tool, and saves the result to that route's
//! history in the editor.

use std::error::Error;
use std::ffi::OsString;
use std::path::Path;

use steelgum::error_chain::ErrorChain;
use steelgum::job::JobControl;
use steelgum::playtest::run_and_record;

/// Print the run as JSON and return whether the route passed.
pub(crate) fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn Error>> {
    let (worktree, route, release) = match arguments {
        [worktree, route] => (worktree, route, false),
        [worktree, route, flag] if flag == "--release" => (worktree, route, true),
        _ => return Err(usage.into()),
    };
    let worktree = Path::new(worktree).canonicalize().map_err(|error| {
        format!(
            "Could not open {}: {}",
            Path::new(worktree).display(),
            ErrorChain(&error)
        )
    })?;
    let state = steelgum_user_folders::state().map_err(|error| {
        format!(
            "No Steelgum state folder is available ({}). Set STEELGUM_STATE_DIR",
            ErrorChain(&error)
        )
    })?;
    let control = JobControl::default();
    // Children run in their own process group, so Ctrl+C must stop them through the job.
    ctrlc::set_handler({
        let control = control.clone();
        move || control.cancel()
    })?;
    let route = Path::new(route);
    let run = run_and_record(&worktree, &state, route, release, &control).map_err(|error| {
        format!(
            "Playtest {} could not run: {}",
            route.display(),
            ErrorChain(&error)
        )
    })?;
    println!("{}", serde_json::to_string_pretty(&run)?);
    Ok(run.passed)
}

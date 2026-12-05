//! `cargo dev --playtest`: run one playtest route without the desktop app.
//!
//! It calls the same Steelgum operation as **Build Game → Playtests** and the
//! `steelgum_run_playtest` MCP tool, and saves the result to that route's
//! history in the editor.

use std::error::Error;
use std::ffi::OsString;
use std::path::Path;

use steelgum::job::JobControl;
use steelgum::playtest::{TRACE_STATE_FLAG, run_and_record};
use steelgum_platform::error_chain::ErrorChain;

/// Print the run as JSON and return whether the route passed.
pub(crate) fn run(arguments: &[OsString], usage: &str) -> Result<bool, Box<dyn Error>> {
    let [worktree, route, flags @ ..] = arguments else {
        return Err(usage.into());
    };
    let (mut release, mut trace_state) = (false, false);
    for flag in flags {
        match flag.to_str() {
            Some("--release") if !release => release = true,
            Some(TRACE_STATE_FLAG) if !trace_state => trace_state = true,
            _ => return Err(usage.into()),
        }
    }
    let worktree = Path::new(worktree).canonicalize().map_err(|error| {
        format!(
            "Could not open {}: {}",
            Path::new(worktree).display(),
            ErrorChain(&error)
        )
    })?;
    let state = steelgum_platform::user_folders::state().map_err(|error| {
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
    let run = run_and_record(&worktree, &state, route, release, trace_state, &control).map_err(
        |error| {
            format!(
                "Playtest {} could not run: {}",
                route.display(),
                ErrorChain(&error)
            )
        },
    )?;
    println!("{}", serde_json::to_string_pretty(&run)?);
    Ok(run.passed)
}

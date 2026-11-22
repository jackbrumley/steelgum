//! How Steelgum starts a game build and a game runner.
//!
//! Builds and runs use every CPU at normal priority. To cap Cargo's parallel
//! jobs, set Cargo's own `CARGO_BUILD_JOBS`.

use std::error::Error;
use std::ffi::OsStr;
use std::process::Command;

pub fn build_command(cargo: &OsStr) -> Result<Command, Box<dyn Error>> {
    let mut command = Command::new(cargo);
    command.arg("build");
    Ok(command)
}

/// Run a headless game check.
pub fn playtest_command(runner: &OsStr) -> Result<Command, Box<dyn Error>> {
    Ok(Command::new(runner))
}

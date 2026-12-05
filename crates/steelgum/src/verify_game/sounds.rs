//! The `sounds` step: the sound events the game declares against the
//! project's sound banks.
//!
//! The game's runner prints its declaration with `--describe`, so this step
//! builds and runs it through Cargo: the project's `runner` manifest and
//! binary when `steelgum.json` names them, otherwise the game folder's own
//! package.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::declaration::{DESCRIBE_FLAG, GameDeclaration};
use crate::job::{JobControl, spawn, take_pipe, wait};
use crate::project::ProjectManifest;
use steelgum_platform::error_chain::ErrorChain;

/// Whether every declared sound fits a bank event, and what was found.
pub(super) fn check(game: &Path, locked: bool, control: &JobControl) -> (bool, String) {
    let declaration = match describe(game, locked, control) {
        Ok(declaration) => declaration,
        Err(error) => return (false, error),
    };
    if declaration.sounds.is_empty() {
        return (true, "the game declares no sound events".into());
    }
    let banks = match crate::audio::load_banks(game, crate::kinds::NamedFiles::Check) {
        Ok(banks) => banks,
        Err(error) => return (false, error),
    };
    let problems = crate::audio::undefined_sounds(&declaration.sounds, &banks);
    if problems.is_empty() {
        (
            true,
            format!(
                "{} declared sound events fit the project's {} sound banks",
                declaration.sounds.len(),
                banks.len()
            ),
        )
    } else {
        (false, problems.join("; "))
    }
}

/// Build and run the game's runner with `--describe`.
fn describe(game: &Path, locked: bool, control: &JobControl) -> Result<GameDeclaration, String> {
    let mut command = Command::new("cargo");
    command
        .current_dir(game)
        // Let the game's rust-toolchain.toml select its toolchain.
        .env_remove("RUSTUP_TOOLCHAIN")
        .args(["run", "--quiet"]);
    if locked {
        command.arg("--locked");
    }
    let manifest =
        ProjectManifest::discover(game).map_err(|error| ErrorChain(&error).to_string())?;
    if let Some(runner) = manifest
        .as_ref()
        .and_then(|manifest| manifest.runner.as_ref())
    {
        command
            .arg("--manifest-path")
            .arg(game.join(&runner.manifest))
            .args(["--bin", &runner.binary]);
    }
    command
        .args(["--", DESCRIBE_FLAG])
        .stdout(Stdio::piped())
        // The build's own output goes where the person or the log can see it.
        .stderr(Stdio::inherit());
    let mut child = spawn(&mut command)
        .map_err(|error| format!("could not start Cargo: {}", ErrorChain(&error)))?;
    let mut stdout = take_pipe(child.stdout.take(), "the runner's stdout")
        .map_err(|error| ErrorChain(&error).to_string())?;
    let mut text = String::new();
    stdout.read_to_string(&mut text).map_err(|error| {
        format!(
            "could not read the runner's declaration: {}",
            ErrorChain(&error)
        )
    })?;
    match wait(&mut child, control).map_err(|error| ErrorChain(&error).to_string())? {
        Some(status) if status.success() => {}
        Some(status) => return Err(format!("cargo run -- {DESCRIBE_FLAG} failed with {status}")),
        None => return Err(format!("cargo run -- {DESCRIBE_FLAG} was cancelled")),
    }
    GameDeclaration::parse(&text).map_err(|error| ErrorChain(&error).to_string())
}

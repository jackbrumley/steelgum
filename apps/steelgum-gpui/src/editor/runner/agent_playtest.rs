//! Agent runs of the game through the editor's own build path: playtests and captures.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context as _, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use steelgum::project::{ProjectManifest, resolve_project_path};

use super::playtests::history;
use super::{JobControl, Program, Runner, spawn, wait};

/// The shot list format the runner reads with `--capture`. See docs/agent-interface.md.
const SHOT_LIST_VERSION: u32 = 1;
const MAX_SHOTS: usize = 8;
/// Agent capture runs kept per worktree in the state directory.
const KEEP_CAPTURE_RUNS: usize = 10;

/// The project's Cargo runner, as Build Game uses it.
fn cargo_runner(worktree: &Path) -> Result<Runner> {
    let manifest =
        ProjectManifest::discover(worktree)?.context("The project's steelgum.json is missing")?;
    let runner = manifest
        .runner
        .context("This project does not declare a Cargo runner")?;
    Ok(Runner {
        program: Program::Cargo {
            manifest: resolve_project_path(worktree, &runner.manifest)?,
            binary: runner.binary,
            checkout_toolchain: false,
        },
        worktree: worktree.to_owned(),
        scene: None,
    })
}

/// Build the project's runner, run one route, and save the result to the editor's history.
///
/// The result appears under **Build Game → Playtests → History** for that route.
pub(crate) fn run_playtest(
    worktree: &Path,
    state: &Path,
    route: &Path,
    release: bool,
) -> Result<Value> {
    let runner = cargo_runner(worktree)?;
    let control = JobControl::default();
    let outcome = runner
        .execute_playtest(route.to_owned(), release, &control)
        .with_context(|| format!("Playtest {} could not run", route.display()))?
        .context("The playtest was cancelled")?;
    let result = &outcome.result;
    let finished_at = chrono::Utc::now().timestamp_millis();
    let saved = history::write_run(
        &history::directory(state, worktree, route),
        result,
        finished_at,
        &Err("Agent playtests run without a viewport capture".to_owned()),
    );
    let result_json = serde_json::to_value(result)?;
    Ok(json!({
        "passed": result_json["passed"],
        "result": result_json,
        "log": control.output(),
        "history": match saved {
            Ok(path) => json!({"saved": path}),
            Err(error) => json!({"error": format!("{error:#}")}),
        },
    }))
}

/// Build the game, show each shot in a real game window, and return the screenshots.
///
/// `shots` follows the runner's shot list format. The captures are saved under
/// the Steelgum state directory so they outlive this call.
pub(crate) fn capture_game(
    worktree: &Path,
    state: &Path,
    scene: Option<&Path>,
    shots: Vec<Value>,
    release: bool,
) -> Result<Value> {
    ensure!(
        (1..=MAX_SHOTS).contains(&shots.len()),
        "Request between 1 and {MAX_SHOTS} shots"
    );
    let runner = cargo_runner(worktree)?;
    let control = JobControl::default();
    let executable = runner
        .executable(release, &control)?
        .context("The build was cancelled")?;
    let directory = capture_directory(state, worktree)?;
    let list = directory.join("shots.json");
    std::fs::write(
        &list,
        serde_json::to_vec_pretty(&json!({"version": SHOT_LIST_VERSION, "shots": shots}))?,
    )?;
    let mut command = steelgum::build::playtest_command(executable.as_os_str())
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    command.current_dir(worktree);
    if let Some(scene) = scene {
        command
            .arg("--scene")
            .arg(resolve_project_path(worktree, scene)?);
    }
    command
        .arg("--capture")
        .arg(&list)
        .arg("--capture-dir")
        .arg(&directory)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = spawn(&mut command).context("Could not start the game for capture")?;
    // Read the log on a thread so a chatty game cannot fill the pipe and stall.
    let mut pipe = child.stderr.take().context("Game log unavailable")?;
    let reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let mut text = String::new();
        pipe.read_to_string(&mut text).map(|_| text)
    });
    let status = wait(&mut child, &control)?.context("The capture was cancelled")?;
    let log = reader
        .join()
        .map_err(|_| anyhow::anyhow!("Game log reader stopped"))??;
    if !status.success() {
        bail!(
            "The game exited with {status} during capture\n{}",
            tail(&log, 40)
        );
    }
    let captures: Vec<_> = shots
        .iter()
        .filter_map(|shot| shot["name"].as_str())
        .map(|name| {
            let path = directory.join(format!("{name}.png"));
            json!({"name": name, "png_path": path, "saved": path.is_file()})
        })
        .collect();
    Ok(json!({
        "captures": captures,
        "directory": directory,
        "log": tail(&log, 20),
        "build_log": control.output(),
    }))
}

fn capture_directory(state: &Path, worktree: &Path) -> Result<PathBuf> {
    let key = format!(
        "{:x}",
        Sha256::digest(worktree.as_os_str().as_encoded_bytes())
    );
    let parent = state.join("agent-captures-v1").join(key);
    std::fs::create_dir_all(&parent)?;
    let mut runs: Vec<_> = std::fs::read_dir(&parent)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_dir())
        .collect();
    runs.sort();
    for old in runs.iter().rev().skip(KEEP_CAPTURE_RUNS - 1) {
        std::fs::remove_dir_all(old)
            .with_context(|| format!("Could not remove old capture {}", old.display()))?;
    }
    let directory = parent.join(format!("{:019}", chrono::Utc::now().timestamp_millis()));
    std::fs::create_dir_all(&directory)?;
    Ok(directory)
}

fn tail(text: &str, lines: usize) -> String {
    let all: Vec<_> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

//! Captures of the real game for the `steelgum_play` MCP tool.
//!
//! Steelgum builds the project's Cargo runner, asks it for its game
//! declaration, checks the request against the capture interface the
//! declaration implies and runs the runner's capture mode with the
//! resulting shot list. A runner that predates the declaration is asked for
//! its capture interface instead. Version 2 renders offscreen, so no window
//! opens. A declaring runner also writes each screenshot's published state
//! and frame times, which the result carries. See "Runner capture interface"
//! and "Game declaration" in docs/agent-interface.md.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use steelgum::capture::{
    CaptureInterface, CaptureResults, INTERFACE_FLAG, PlannedImage, RESULTS_FILE, plan,
};
use steelgum::declaration::{DESCRIBE_FLAG, GameDeclaration};
use steelgum::job::{JobControl, spawn, wait};
use steelgum::playtest::project_runner;
use steelgum::project::resolve_project_path;

use crate::editor::{capture_directory, tail};
use steelgum_platform::error_chain::ErrorChain;

mod source;
mod strip;

/// How long a runner may take to print its capture interface.
const INTERFACE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a capture run may take once the game is built.
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(600);

/// The `steelgum_play` arguments.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PlayArgs {
    scene: Option<PathBuf>,
    #[serde(default)]
    shots: Vec<Value>,
    #[serde(default)]
    release: bool,
    /// Build and run another Git worktree of this project instead.
    worktree: Option<PathBuf>,
    /// Return the runner's capture interface without taking shots.
    #[serde(default)]
    describe: bool,
}

/// Build the game, check the shots against its capture interface, take them
/// and return the screenshots. Captures live under the state directory.
pub(crate) fn play(project: &Path, state: &Path, args: PlayArgs) -> Result<Value> {
    if args.describe != args.shots.is_empty() {
        bail!(
            "Pass shots to capture, or describe: true without shots to read the capture interface"
        );
    }
    let worktree = source::build_worktree(project, args.worktree.as_deref())?;
    let control = JobControl::default();
    let executable = project_runner(&worktree)?
        .prepare(args.release, &control)?
        .context("The build was cancelled")?;
    let described = describe(&executable, &worktree)?;
    let (mut interface, interface_note) = (described.interface, described.note);
    // A shot's `rig` names a rig of the project's camera profile, which is
    // project data rather than part of the runner's declaration.
    interface.rigs = steelgum::camera::rig_names(&worktree)
        .map_err(|message| anyhow::anyhow!("The camera profile: {message}"))?;
    if args.describe {
        return Ok(json!({
            "declaration": described.declaration.as_ref().map(GameDeclaration::describe),
            "interface": interface,
            "interface_note": interface_note,
            "worktree": worktree,
            "build_log": control.output(),
        }));
    }
    let plan = plan(&interface, args.shots)?;
    let directory = capture_directory(state, project)?;
    // A runner that declares itself writes fresh results; never read a previous run's.
    let results_file = directory.join(RESULTS_FILE);
    if results_file.exists() {
        std::fs::remove_file(&results_file)
            .with_context(|| format!("Could not remove {}", results_file.display()))?;
    }
    let list = directory.join("shots.json");
    std::fs::write(&list, serde_json::to_vec_pretty(&plan.list)?)?;
    let mut command = steelgum::build::playtest_command(executable.as_os_str())
        .map_err(|error| anyhow::anyhow!("{}", ErrorChain(&*error)))?;
    command.current_dir(&worktree);
    if let Some(scene) = &args.scene {
        command
            .arg("--scene")
            .arg(resolve_project_path(&worktree, scene)?);
    }
    command
        .arg("--capture")
        .arg(&list)
        .arg("--capture-dir")
        .arg(&directory);
    let run = run(command, CAPTURE_TIMEOUT).context("Could not run the game for capture")?;
    if !run.success {
        bail!(
            "The game exited with {} during capture\n{}",
            run.status,
            tail(&run.log, 40)
        );
    }
    let results = match described.declaration {
        Some(_) => Some(CaptureResults::read(&directory).map_err(anyhow::Error::msg)?),
        None => None,
    };
    let mut captures = Vec::new();
    for image in &plan.images {
        let mut capture = match image {
            PlannedImage::Shot(name) => {
                let path = directory.join(format!("{name}.png"));
                json!({"name": name, "png_path": path, "saved": path.is_file()})
            }
            PlannedImage::Strip { name, frames } => strip::join(&directory, name, frames)?,
        };
        if let Some(results) = &results {
            attach_results(&mut capture, image, results);
        }
        captures.push(capture);
    }
    Ok(json!({
        "captures": captures,
        "directory": directory,
        "window": if interface.offscreen { "offscreen" } else { "visible" },
        "interface_version": interface.version,
        "interface_note": interface_note,
        "worktree": worktree,
        "log": tail(&run.log, 20),
        "build_log": control.output(),
    }))
}

/// What the runner says it accepts and publishes.
struct Described {
    /// `None` for a runner that predates the game declaration.
    declaration: Option<GameDeclaration>,
    interface: CaptureInterface,
    note: Option<String>,
}

/// Ask the runner for its game declaration. A runner that does not know
/// the flag is asked for its version 2 capture interface; one that knows
/// neither reads version 1 shot lists in a visible window. The note says so.
fn describe(executable: &Path, worktree: &Path) -> Result<Described> {
    let ask = |flag: &str| {
        let mut command = Command::new(executable);
        command.current_dir(worktree).arg(flag);
        run(command, INTERFACE_TIMEOUT)
            .with_context(|| format!("Could not ask the runner for {flag}"))
    };
    let described = ask(DESCRIBE_FLAG)?;
    if described.success {
        let declaration = GameDeclaration::parse(&described.stdout)?;
        return Ok(Described {
            interface: declaration.capture_interface(),
            declaration: Some(declaration),
            note: None,
        });
    }
    let interface = ask(INTERFACE_FLAG)?;
    if interface.success {
        // The capture interface is the declaration's predecessor: shot fields, no state.
        return Ok(Described {
            declaration: None,
            interface: CaptureInterface::parse(&interface.stdout)?,
            note: Some(format!(
                "The runner predates the game declaration ({DESCRIBE_FLAG} exited with {}), so results carry no state or frame times.",
                described.status
            )),
        });
    }
    Ok(Described {
        declaration: None,
        interface: CaptureInterface::version_1(),
        note: Some(format!(
            "The runner does not describe its capture interface ({INTERFACE_FLAG} exited with {}), so Steelgum wrote a version 1 shot list and the game showed a window. {}",
            interface.status,
            tail(&interface.log, 3)
        )),
    })
}

/// Add each screenshot's published state and frame times to its capture.
/// A strip lists them per frame.
fn attach_results(capture: &mut Value, image: &PlannedImage, results: &CaptureResults) {
    let result = |name: &str| match results.screenshot(name) {
        Some(result) => json!({
            "state": result.state,
            "state_problems": result.state_problems,
            "frame_times": result.frame_times,
        }),
        None => json!({"missing": format!("The runner wrote no results for {name}")}),
    };
    match image {
        PlannedImage::Shot(name) => {
            if let (Value::Object(capture), Value::Object(found)) = (capture, result(name)) {
                capture.extend(found);
            }
        }
        PlannedImage::Strip { frames, .. } => {
            let frames: Vec<_> = frames
                .iter()
                .map(|frame| json!({"name": frame, "results": result(frame)}))
                .collect();
            capture["frame_results"] = json!(frames);
        }
    }
}

struct Finished {
    success: bool,
    status: String,
    stdout: String,
    log: String,
}

/// Run a process with captured output, stopping it after `timeout`.
fn run(mut command: Command, timeout: Duration) -> Result<Finished> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(&mut command)?;
    // Read both pipes on threads so a chatty game cannot fill one and stall.
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                pipe.read_to_string(&mut text)?;
            }
            Ok::<_, std::io::Error>(text)
        })
    };
    let stdout = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let stderr = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let control = JobControl::default();
    let (finished, timer) = mpsc::channel::<()>();
    let watchdog = control.clone();
    std::thread::spawn(move || {
        if timer.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
            watchdog.cancel();
        }
    });
    let status = wait(&mut child, &control)?;
    let _ = finished.send(());
    let joined = |reader: std::thread::JoinHandle<std::io::Result<String>>| {
        reader
            .join()
            .map_err(|_| anyhow::anyhow!("A process output reader stopped"))?
            .context("Could not read the process output")
    };
    let (stdout, log) = (joined(stdout)?, joined(stderr)?);
    let Some(status) = status else {
        bail!(
            "The process did not finish within {} s\n{}",
            timeout.as_secs(),
            tail(&log, 20)
        );
    };
    Ok(Finished {
        success: status.success(),
        status: status.to_string(),
        stdout,
        log,
    })
}

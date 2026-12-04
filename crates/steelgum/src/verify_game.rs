//! Verify a game project against one Steelgum checkout.
//!
//! The sequence is the one a game's CI needs: the compatibility check of every
//! authored file, a check that the game's Steelgum path dependencies point at
//! this checkout, then `cargo fmt --check`, Clippy with warnings denied and
//! the tests. Cargo steps pass `--locked` when the game has a `Cargo.lock`.
//! Every step runs even after a failure, so one run reports everything.
//! `cargo dev verify-game` and the `steelgum_verify_game` MCP tool both call
//! [`verify`].

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;

use crate::compatibility::{CompatibilityReport, check_project};
use crate::job::{JobControl, spawn, take_pipe, wait};

mod dependency;

pub use dependency::EngineCheckout;

/// Lines of output kept for a failed Cargo step.
const OUTPUT_TAIL: usize = 60;

/// One step's outcome.
#[derive(Debug, Serialize)]
pub struct StepResult {
    pub name: &'static str,
    pub passed: bool,
    /// One line: what passed, or why it failed.
    pub summary: String,
    /// The command line, for Cargo steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub seconds: f64,
    /// The last lines of output of a failed Cargo step.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output: String,
}

/// The whole run.
#[derive(Debug, Serialize)]
pub struct GameVerification {
    pub passed: bool,
    /// True when the run was cancelled before every step finished.
    pub cancelled: bool,
    pub game: PathBuf,
    pub engine: EngineCheckout,
    pub steps: Vec<StepResult>,
    pub compatibility: CompatibilityReport,
}

/// Progress for a caller that shows each step as it runs.
pub enum Progress<'a> {
    Starting {
        index: usize,
        total: usize,
        name: &'static str,
    },
    Finished(&'a StepResult),
}

/// The Cargo steps, in order, with the arguments after `cargo`.
fn cargo_steps(locked: bool) -> [(&'static str, Vec<&'static str>); 3] {
    let lock = |args: &[&'static str]| {
        let mut args = args.to_vec();
        if locked {
            args.insert(1, "--locked");
        }
        args
    };
    [
        ("format", vec!["fmt", "--check"]),
        (
            "clippy",
            lock(&["clippy", "--all-targets", "--", "-D", "warnings"]),
        ),
        ("test", lock(&["test"])),
    ]
}

/// Names of every step, in the order [`verify`] runs them.
pub const STEPS: [&str; 5] = [
    "compatibility",
    "steelgum-dependency",
    "format",
    "clippy",
    "test",
];

/// Run every step against the game at `game`, checked by the engine
/// checkout at `engine_root`. Cargo output is echoed to standard error.
pub fn verify(
    game: &Path,
    engine_root: &Path,
    control: &JobControl,
    mut progress: impl FnMut(Progress<'_>),
) -> io::Result<GameVerification> {
    let game = game.canonicalize()?;
    let engine = EngineCheckout::read(engine_root);
    let mut steps = Vec::new();
    let mut step = |name, run: &mut dyn FnMut() -> StepResult| {
        progress(Progress::Starting {
            index: steps.len() + 1,
            total: STEPS.len(),
            name,
        });
        let started = Instant::now();
        let mut result = run();
        result.seconds = started.elapsed().as_secs_f64();
        progress(Progress::Finished(&result));
        steps.push(result);
    };

    let compatibility = check_project(&game);
    step("compatibility", &mut || {
        result(
            "compatibility",
            compatibility.valid,
            format!(
                "{} files read: {} errors, {} warnings",
                compatibility.checked.len(),
                compatibility.errors.len(),
                compatibility.warnings.len()
            ),
        )
    });
    step("steelgum-dependency", &mut || {
        let (passed, summary) = dependency::check(&game, &engine);
        result("steelgum-dependency", passed, summary)
    });
    let locked = game.join("Cargo.lock").is_file();
    let mut cancelled = false;
    for (name, args) in cargo_steps(locked) {
        if control.cancelled() {
            cancelled = true;
            break;
        }
        step(name, &mut || run_cargo(name, &game, &args, control));
    }
    cancelled |= control.cancelled();
    Ok(GameVerification {
        passed: !cancelled && steps.iter().all(|step| step.passed),
        cancelled,
        game,
        engine,
        steps,
        compatibility,
    })
}

fn result(name: &'static str, passed: bool, summary: String) -> StepResult {
    StepResult {
        name,
        passed,
        summary,
        command: None,
        seconds: 0.0,
        output: String::new(),
    }
}

fn run_cargo(name: &'static str, game: &Path, args: &[&str], control: &JobControl) -> StepResult {
    let command_line = format!("cargo {}", args.join(" "));
    let tail = Mutex::new(VecDeque::new());
    let outcome = (|| -> Result<Option<std::process::ExitStatus>, String> {
        let mut command = Command::new("cargo");
        command
            .current_dir(game)
            // Let the game's rust-toolchain.toml select its toolchain.
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child =
            spawn(&mut command).map_err(|error| format!("could not start Cargo: {error}"))?;
        let stdout = take_pipe(child.stdout.take(), "Cargo stdout").map_err(|e| e.to_string())?;
        let stderr = take_pipe(child.stderr.take(), "Cargo stderr").map_err(|e| e.to_string())?;
        std::thread::scope(|scope| {
            let out = scope.spawn(|| echo(stdout, control, &tail));
            let err = scope.spawn(|| echo(stderr, control, &tail));
            let status = wait(&mut child, control).map_err(|error| error.to_string())?;
            for reader in [out, err] {
                reader
                    .join()
                    .map_err(|_| "the Cargo output reader stopped".to_owned())?
                    .map_err(|error| format!("could not read Cargo output: {error}"))?;
            }
            Ok(status)
        })
    })();
    let output = tail
        .into_inner()
        .map(|lines| lines.into_iter().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let (passed, summary) = match outcome {
        Ok(Some(status)) if status.success() => (true, format!("{command_line} passed")),
        Ok(Some(status)) => (false, format!("{command_line} failed with {status}")),
        Ok(None) => (false, format!("{command_line} was cancelled")),
        Err(error) => (false, format!("{command_line}: {error}")),
    };
    StepResult {
        command: Some(command_line),
        output: if passed { String::new() } else { output },
        ..result(name, passed, summary)
    }
}

/// Echo each line to standard error, record it for progress and keep the tail.
fn echo(
    input: impl io::Read,
    control: &JobControl,
    tail: &Mutex<VecDeque<String>>,
) -> io::Result<()> {
    for line in BufReader::new(input).lines() {
        let line = line?;
        eprintln!("{line}");
        control.record(line.clone());
        if let Ok(mut tail) = tail.lock() {
            if tail.len() == OUTPUT_TAIL {
                tail.pop_front();
            }
            tail.push_back(line);
        }
    }
    Ok(())
}

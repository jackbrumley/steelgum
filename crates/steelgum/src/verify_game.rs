//! Verify a game project against one Steelgum checkout.
//!
//! The sequence is the one a game's CI needs: the compatibility check of every
//! authored file, a check that the game's Steelgum path dependencies point at
//! this checkout, then `cargo fmt --check`, Clippy with warnings denied,
//! the tests, and the sound events the game declares against its sound
//! banks. Cargo steps pass `--locked` when the game has a `Cargo.lock`.
//! Every selected step runs even after a failure, so one run reports
//! everything. `cargo dev verify-game` and the `steelgum_verify_game` MCP tool
//! both call [`select_steps`] and [`verify`].

use std::collections::VecDeque;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Instant;

use serde::Serialize;

use crate::compatibility::{CompatibilityReport, check_project};
use crate::job::{JobControl, spawn, take_pipe, wait};
use steelgum_platform::error_chain::ErrorChain;

mod cargo_output;
mod dependency;
mod sounds;

use cargo_output::{Findings, OutputReader};
pub use dependency::EngineCheckout;

/// Lines of full output kept for a failed Cargo step in a verbose run.
const OUTPUT_TAIL: usize = 60;

/// Names of every step, in the order [`verify`] runs them.
pub const STEPS: [&str; 6] = [
    "compatibility",
    "steelgum-dependency",
    "format",
    "clippy",
    "test",
    "sounds",
];

/// What to run and how much output to keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// The steps to run, from [`select_steps`].
    pub steps: Vec<&'static str>,
    /// Echo every Cargo output line to standard error and keep the last lines
    /// of a failed step. Otherwise only error lines are echoed and kept.
    pub verbose: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            steps: STEPS.to_vec(),
            verbose: false,
        }
    }
}

/// The steps to run: `only` (every step when empty) without `skip`, in
/// [`STEPS`] order. Rejects unknown names and a selection with no steps.
pub fn select_steps<S: AsRef<str>>(only: &[S], skip: &[S]) -> Result<Vec<&'static str>, String> {
    for name in only.iter().chain(skip) {
        let name = name.as_ref();
        if !STEPS.contains(&name) {
            return Err(format!(
                "unknown step {name:?}; the steps are {}",
                STEPS.join(", ")
            ));
        }
    }
    let named = |list: &[S], step: &str| list.iter().any(|name| name.as_ref() == step);
    let steps: Vec<_> = STEPS
        .into_iter()
        .filter(|step| (only.is_empty() || named(only, step)) && !named(skip, step))
        .collect();
    if steps.is_empty() {
        return Err("the step selection leaves no step to run".into());
    }
    Ok(steps)
}

/// One step's outcome.
#[derive(Debug, Serialize)]
pub struct StepResult {
    pub name: &'static str,
    pub passed: bool,
    /// One line: what passed, or why it failed and where the first error is.
    pub summary: String,
    /// The command line, for Cargo steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub seconds: f64,
    /// The first error's `file:line`, for a failed Cargo step that names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// Error lines and compiler errors of a failed Cargo step.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    /// Errors past the ones listed.
    #[serde(skip_serializing_if = "is_zero")]
    pub omitted_errors: usize,
    /// The last lines of full output of a failed Cargo step, in a verbose run.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub output: String,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

/// The whole run.
#[derive(Debug, Serialize)]
pub struct GameVerification {
    /// True when every selected step passed.
    pub passed: bool,
    /// True when the run was cancelled before every step finished.
    pub cancelled: bool,
    pub game: PathBuf,
    pub engine: EngineCheckout,
    pub steps: Vec<StepResult>,
    /// Steps left out by the selection.
    pub skipped: Vec<&'static str>,
    /// The compatibility report, when that step ran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<CompatibilityReport>,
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

/// The arguments after `cargo` for a Cargo step.
fn cargo_arguments(name: &str, locked: bool) -> Vec<&'static str> {
    let (subcommand, rest): (_, &[_]) = match name {
        "format" => return vec!["fmt", "--check"],
        "clippy" => ("clippy", &["--all-targets", "--", "-D", "warnings"]),
        _ => ("test", &[]),
    };
    let mut args = vec![subcommand];
    if locked {
        args.push("--locked");
    }
    // JSON diagnostics carry exact spans for the error summary.
    args.push("--message-format=json");
    args.extend_from_slice(rest);
    args
}

/// Run the selected steps against the game at `game`, checked by the engine
/// checkout at `engine_root`.
pub fn verify(
    game: &Path,
    engine_root: &Path,
    options: &Options,
    control: &JobControl,
    mut progress: impl FnMut(Progress<'_>),
) -> io::Result<GameVerification> {
    let game = game.canonicalize()?;
    let engine = EngineCheckout::read(engine_root);
    let total = options.steps.len();
    let mut steps = Vec::new();
    let mut step = |name, run: &mut dyn FnMut() -> StepResult| {
        progress(Progress::Starting {
            index: steps.len() + 1,
            total,
            name,
        });
        let started = Instant::now();
        let mut result = run();
        result.seconds = started.elapsed().as_secs_f64();
        progress(Progress::Finished(&result));
        steps.push(result);
    };

    let locked = game.join("Cargo.lock").is_file();
    let mut compatibility = None;
    let mut cancelled = false;
    for &name in &options.steps {
        if control.cancelled() {
            cancelled = true;
            break;
        }
        match name {
            "compatibility" => step(name, &mut || {
                let report = check_project(&game);
                let summary = format!(
                    "{} files read: {} errors, {} warnings",
                    report.checked.len(),
                    report.errors.len(),
                    report.warnings.len()
                );
                let passed = report.valid;
                compatibility = Some(report);
                result(name, passed, summary)
            }),
            "steelgum-dependency" => step(name, &mut || {
                let (passed, summary) = dependency::check(&game, &engine);
                result(name, passed, summary)
            }),
            "format" | "clippy" | "test" => step(name, &mut || {
                run_cargo(
                    name,
                    &game,
                    &cargo_arguments(name, locked),
                    options,
                    control,
                )
            }),
            "sounds" => step(name, &mut || {
                let (passed, summary) = sounds::check(&game, locked, control);
                result(name, passed, summary)
            }),
            unknown => step(unknown, &mut || {
                result(
                    unknown,
                    false,
                    format!("{unknown} is not a verify-game step"),
                )
            }),
        }
    }
    cancelled |= control.cancelled();
    Ok(GameVerification {
        passed: !cancelled && steps.iter().all(|step| step.passed),
        cancelled,
        game,
        engine,
        steps,
        skipped: STEPS
            .into_iter()
            .filter(|step| !options.steps.contains(step))
            .collect(),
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
        location: None,
        errors: Vec::new(),
        omitted_errors: 0,
        output: String::new(),
    }
}

/// The output a Cargo step collects while it runs.
struct Collected<'a> {
    reader: OutputReader<'a>,
    tail: VecDeque<String>,
}

fn run_cargo(
    name: &'static str,
    game: &Path,
    args: &[&str],
    options: &Options,
    control: &JobControl,
) -> StepResult {
    let command_line = format!("cargo {}", args.join(" "));
    let collected = Mutex::new(Collected {
        reader: OutputReader::new(game),
        tail: VecDeque::new(),
    });
    let outcome = (|| -> Result<Option<std::process::ExitStatus>, String> {
        let mut command = Command::new("cargo");
        command
            .current_dir(game)
            // Let the game's rust-toolchain.toml select its toolchain.
            .env_remove("RUSTUP_TOOLCHAIN")
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = spawn(&mut command)
            .map_err(|error| format!("could not start Cargo: {}", ErrorChain(&error)))?;
        let stdout = take_pipe(child.stdout.take(), "Cargo stdout")
            .map_err(|e| ErrorChain(&e).to_string())?;
        let stderr = take_pipe(child.stderr.take(), "Cargo stderr")
            .map_err(|e| ErrorChain(&e).to_string())?;
        std::thread::scope(|scope| {
            let out = scope.spawn(|| echo(stdout, options.verbose, control, &collected));
            let err = scope.spawn(|| echo(stderr, options.verbose, control, &collected));
            let status =
                wait(&mut child, control).map_err(|error| ErrorChain(&error).to_string())?;
            for reader in [out, err] {
                reader
                    .join()
                    .map_err(|_| "the Cargo output reader stopped".to_owned())?
                    .map_err(|error| {
                        format!("could not read Cargo output: {}", ErrorChain(&error))
                    })?;
            }
            Ok(status)
        })
    })();
    let (findings, tail) = match collected.into_inner() {
        Ok(collected) => (collected.reader.finish(), collected.tail),
        Err(_) => (Findings::default(), VecDeque::new()),
    };
    let (passed, summary) = match outcome {
        Ok(Some(status)) if status.success() => (true, format!("{command_line} passed")),
        Ok(Some(status)) => (false, failure(&command_line, &status, &findings)),
        Ok(None) => (false, format!("{command_line} was cancelled")),
        Err(message) => (false, format!("{command_line}: {message}")),
    };
    let mut result = StepResult {
        command: Some(command_line),
        ..result(name, passed, summary)
    };
    if !passed {
        result.location = findings.location;
        result.errors = findings.errors;
        result.omitted_errors = findings.omitted;
        result.output = Vec::from(tail).join("\n");
    }
    result
}

fn failure(command_line: &str, status: &std::process::ExitStatus, findings: &Findings) -> String {
    match &findings.location {
        Some(location) => format!("{command_line} failed with {status}; first error at {location}"),
        None => format!("{command_line} failed with {status}"),
    }
}

/// Read each line, record it for progress and echo it to standard error:
/// every line in a verbose run, otherwise error lines only. A verbose run
/// also keeps the tail of the readable log.
fn echo(
    input: impl io::Read,
    verbose: bool,
    control: &JobControl,
    collected: &Mutex<Collected<'_>>,
) -> io::Result<()> {
    for line in BufReader::new(input).lines() {
        let line = line?;
        let Ok(mut collected) = collected.lock() else {
            continue;
        };
        let read = collected.reader.read(&line);
        let shown = if verbose { read.log } else { read.error };
        let Some(shown) = shown else {
            continue;
        };
        eprintln!("{shown}");
        control.record(shown.clone());
        if verbose {
            if collected.tail.len() == OUTPUT_TAIL {
                collected.tail.pop_front();
            }
            collected.tail.push_back(shown);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_steps_in_order_and_rejects_unknown_or_empty_selections() {
        let none: [&str; 0] = [];
        assert_eq!(select_steps(&none, &none).unwrap(), STEPS);
        assert_eq!(
            select_steps(&["test", "compatibility"], &none).unwrap(),
            ["compatibility", "test"]
        );
        assert_eq!(
            select_steps(&none, &["clippy", "test"]).unwrap(),
            ["compatibility", "steelgum-dependency", "format", "sounds"]
        );
        let unknown = select_steps(&["lint"], &none).unwrap_err();
        assert!(unknown.contains("unknown step \"lint\""), "{unknown}");
        assert!(select_steps(&["test"], &["test"]).is_err());
    }

    #[test]
    fn cargo_steps_ask_for_json_diagnostics_and_honour_the_lock() {
        assert_eq!(cargo_arguments("format", true), ["fmt", "--check"]);
        assert_eq!(
            cargo_arguments("clippy", true),
            [
                "clippy",
                "--locked",
                "--message-format=json",
                "--all-targets",
                "--",
                "-D",
                "warnings"
            ]
        );
        assert_eq!(
            cargo_arguments("test", false),
            ["test", "--message-format=json"]
        );
    }
}

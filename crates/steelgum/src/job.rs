//! Cancellable child-process jobs: a Cargo build of a game runner and the
//! processes it launches.
//!
//! The editor, the CLI and MCP share these so a build or playtest behaves the
//! same whichever tool started it. A job keeps the last lines of output for a
//! progress line and a failure report, and stops the whole process tree when
//! it is cancelled.

use std::collections::VecDeque;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use steelgum_platform::error_chain::ErrorChain;
use thiserror::Error;

const OUTPUT_LINES: usize = 100;

#[derive(Debug, Error)]
pub enum JobError {
    #[error("could not start the game build")]
    StartCargo(#[source] Box<crate::dependencies::NeedsSetup>),
    #[error("could not prepare the build: {0}")]
    BuildBudget(String),
    #[error("{action}")]
    Io {
        action: &'static str,
        source: io::Error,
    },
    #[error("{0} stopped unexpectedly")]
    ReaderStopped(&'static str),
    #[error("{0} is unavailable")]
    Pipe(&'static str),
    #[error("Cargo manifest {0} has no parent folder")]
    ManifestFolder(PathBuf),
    #[error("Cargo build exited with {status}\n{log}")]
    BuildFailed { status: ExitStatus, log: String },
    #[error("Cargo did not report the built executable")]
    NoExecutable,
    #[error("could not decode Cargo output: {0}")]
    CargoMessage(serde_json::Error),
}

impl JobError {
    pub(crate) fn io(action: &'static str) -> impl FnOnce(io::Error) -> Self {
        move |source| Self::Io { action, source }
    }
}

/// Shared cancellation and recent output for one job.
#[derive(Clone, Default)]
pub struct JobControl(Arc<Signals>);

#[derive(Default)]
struct Signals {
    cancelled: AtomicBool,
    /// When the job is stopped for running too long, if it has a limit.
    deadline: OnceLock<Instant>,
    output: Mutex<Output>,
}

/// Why [`wait`] stopped a process before it exited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// Someone cancelled the job.
    Cancelled,
    /// The job ran past its deadline.
    TimedOut,
}

#[derive(Default)]
struct Output {
    revision: u64,
    lines: VecDeque<String>,
}

impl JobControl {
    /// The output buffer. Each update leaves it whole (a line is pushed or
    /// popped in one step), so a panic in another holder cannot leave it
    /// half written, and its lines stay readable after the lock is poisoned.
    fn lines(&self) -> MutexGuard<'_, Output> {
        self.0.output.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keep a line of output, dropping the oldest beyond the last 100.
    pub fn record(&self, line: String) {
        let mut output = self.lines();
        if output.lines.len() == OUTPUT_LINES {
            output.lines.pop_front();
        }
        output.lines.push_back(line);
        output.revision = output.revision.wrapping_add(1);
    }

    /// The recent output, one line per entry.
    pub fn output(&self) -> String {
        let output = self.lines();
        output
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// A revision that changes with each line, and the latest line.
    pub fn progress(&self) -> (u64, Option<String>) {
        let output = self.lines();
        (output.revision, output.lines.back().cloned())
    }

    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    /// Stop the job's process once `limit` has passed from now. A job's
    /// first limit holds; it cannot be moved later.
    pub fn limit(&self, limit: Duration) {
        // The first deadline stays, so a second call cannot extend a running job.
        let _first = self.0.deadline.set(Instant::now() + limit);
    }

    /// Whether the job must stop now, and why. Cancellation wins over a deadline.
    pub fn stop_reason(&self) -> Option<StopReason> {
        if self.cancelled() {
            Some(StopReason::Cancelled)
        } else if self
            .0
            .deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= *deadline)
        {
            Some(StopReason::TimedOut)
        } else {
            None
        }
    }

    /// Whether both handles control the same job.
    pub fn same_job(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// How to obtain a game runner executable.
#[derive(Clone, Debug)]
pub enum Executable {
    /// Build the binary with Cargo first.
    Cargo(CargoBuild),
    /// An executable that is already built, such as a packaged player.
    Built(PathBuf),
}

#[derive(Clone, Debug)]
pub struct CargoBuild {
    pub manifest: PathBuf,
    pub binary: String,
    /// A specific Cargo executable. The `rustc` beside it builds too, when present.
    /// `None` uses `cargo` from `PATH` with the project's own toolchain.
    pub toolchain: Option<PathBuf>,
}

impl Executable {
    /// Build when needed and return the executable, or `None` when cancelled.
    pub fn prepare(
        &self,
        release: bool,
        control: &JobControl,
    ) -> Result<Option<PathBuf>, JobError> {
        match self {
            Self::Cargo(build) => build.run(release, control),
            Self::Built(path) => Ok(Some(path.clone())),
        }
    }
}

impl CargoBuild {
    /// Build the binary and return its path, or
    /// `None` when cancelled. Compiler messages go to the job's output.
    pub fn run(&self, release: bool, control: &JobControl) -> Result<Option<PathBuf>, JobError> {
        let cargo = self
            .toolchain
            .as_deref()
            .map_or(OsStr::new("cargo"), Path::as_os_str);
        let mut command = crate::build::build_command(cargo)
            .map_err(|error| JobError::BuildBudget(ErrorChain(&*error).to_string()))?;
        command
            .current_dir(
                self.manifest
                    .parent()
                    .ok_or_else(|| JobError::ManifestFolder(self.manifest.clone()))?,
            )
            .env_remove("RUSTUP_TOOLCHAIN")
            .arg("--manifest-path")
            .arg(&self.manifest)
            .args([
                "--bin",
                &self.binary,
                "--message-format=json",
                "--color=never",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(cargo) = &self.toolchain {
            let rustc = cargo.with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
            if rustc.is_file() {
                command.env("RUSTC", rustc);
            }
        }
        if release {
            command.arg("--release");
        }
        let mut child = spawn(&mut command).map_err(|error| {
            JobError::StartCargo(Box::new(crate::dependencies::needs_setup(
                crate::dependencies::DependencyId::Cargo,
                error,
            )))
        })?;
        let stdout = take_pipe(child.stdout.take(), "Cargo stdout")?;
        let stderr = take_pipe(child.stderr.take(), "Cargo stderr")?;
        let (status, artifact) = std::thread::scope(|scope| -> Result<_, JobError> {
            let messages = scope.spawn(|| read_build_messages(stdout, &self.binary, control));
            let diagnostics = scope.spawn(|| read_diagnostics(stderr, control));
            let status =
                wait(&mut child, control).map_err(JobError::io("Could not wait for Cargo"))?;
            diagnostics
                .join()
                .map_err(|_| JobError::ReaderStopped("The Cargo log reader"))?
                .map_err(JobError::io("Could not read the Cargo log"))?;
            let artifact = messages
                .join()
                .map_err(|_| JobError::ReaderStopped("The Cargo output reader"))??;
            Ok((status, artifact))
        })?;
        match status {
            None => Ok(None),
            Some(status) if status.success() => artifact.map(Some).ok_or(JobError::NoExecutable),
            Some(status) => Err(JobError::BuildFailed {
                status,
                log: control.output(),
            }),
        }
    }
}

pub(crate) fn take_pipe<T>(pipe: Option<T>, name: &'static str) -> Result<T, JobError> {
    pipe.ok_or(JobError::Pipe(name))
}

/// Echo each line to standard error and keep it in the job's output.
pub fn read_diagnostics(input: impl io::Read, control: &JobControl) -> io::Result<()> {
    for line in BufReader::new(input).lines() {
        let line = line?;
        eprintln!("{line}");
        control.record(line);
    }
    Ok(())
}

fn read_build_messages(
    input: impl io::Read,
    binary: &str,
    control: &JobControl,
) -> Result<Option<PathBuf>, JobError> {
    let mut executable = None;
    for line in BufReader::new(input).lines() {
        let line = line.map_err(JobError::io("Could not read Cargo output"))?;
        if !line.starts_with('{') {
            continue;
        }
        let message: serde_json::Value =
            serde_json::from_str(&line).map_err(JobError::CargoMessage)?;
        match message["reason"].as_str() {
            Some("compiler-artifact") if message["target"]["name"] == binary => {
                if let Some(path) = message["executable"].as_str() {
                    executable = Some(PathBuf::from(path));
                }
            }
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    eprint!("{rendered}");
                    for line in rendered.lines().filter(|line| line.len() < 1000) {
                        control.record(line.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(executable)
}

/// Start a process in its own process group, so cancellation stops its children too.
pub fn spawn(command: &mut Command) -> io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command.spawn()
}

/// Wait for a process. When the job is cancelled or passes its deadline,
/// stop its process tree and return `None`; [`JobControl::stop_reason`] says why.
pub fn wait(child: &mut Child, control: &JobControl) -> io::Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if control.stop_reason().is_some() {
            let pid = child.id();
            #[cfg(unix)]
            let stopped = Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .status();
            #[cfg(windows)]
            let stopped = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .status();
            #[cfg(not(any(unix, windows)))]
            let stopped: io::Result<ExitStatus> = Err(io::ErrorKind::Unsupported.into());
            if !stopped.is_ok_and(|status| status.success()) && child.try_wait()?.is_none() {
                child.kill()?;
            }
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(75));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_hundred_lines_and_counts_revisions() {
        let control = JobControl::default();
        for index in 0..=OUTPUT_LINES {
            control.record(index.to_string());
        }
        let output = control.output();
        assert!(output.starts_with("1\n"));
        assert_eq!(
            control.progress(),
            (OUTPUT_LINES as u64 + 1, Some(OUTPUT_LINES.to_string()))
        );
        assert!(control.same_job(&control.clone()));
        assert!(!control.same_job(&JobControl::default()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn cancellation_stops_and_reaps_a_process() -> io::Result<()> {
        let mut child = spawn(Command::new("sleep").arg("30"))?;
        let control = JobControl::default();
        control.cancel();
        assert!(wait(&mut child, &control)?.is_none());
        assert!(child.try_wait()?.is_some());
        assert_eq!(control.stop_reason(), Some(StopReason::Cancelled));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_deadline_stops_a_process_that_runs_too_long() -> io::Result<()> {
        let mut child = spawn(Command::new("sleep").arg("30"))?;
        let control = JobControl::default();
        control.limit(Duration::from_millis(100));
        control.limit(Duration::from_secs(60));
        assert!(wait(&mut child, &control)?.is_none());
        assert_eq!(control.stop_reason(), Some(StopReason::TimedOut));
        Ok(())
    }
}

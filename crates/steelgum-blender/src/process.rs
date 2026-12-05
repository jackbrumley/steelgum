//! Starting Blender on a job and collecting its log while it runs.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Mutex, PoisonError};

use steelgum::job::{JobControl, StopReason, spawn, wait};

use steelgum::dependencies::Found;

/// The most log lines a run keeps; Blender is chatty on some steps.
const MAX_LOG_LINES: usize = 20_000;

/// How Blender's process ended.
pub(crate) enum Ended {
    Exited(ExitStatus),
    Stopped(StopReason),
}

/// Run the entry script on a job, recording each output line in the job
/// control, and return how it ended with the full log.
pub(crate) fn run_blender(
    blender: &Found,
    entry: &Path,
    job: &Path,
    work: &Path,
    control: &JobControl,
) -> std::io::Result<(Ended, Vec<String>)> {
    let mut command = Command::new(&blender.path);
    command
        .args([
            "--background",
            "--factory-startup",
            "--python-exit-code",
            "1",
            "--python",
        ])
        .arg(entry)
        .arg("--")
        .arg(job)
        .current_dir(work)
        // The scripts are written fresh for each run; cached bytecode would only litter.
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(&mut command)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("Blender's standard output is unavailable"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("Blender's standard error is unavailable"))?;
    let log = Mutex::new(Vec::new());
    let status = std::thread::scope(|scope| -> std::io::Result<Option<ExitStatus>> {
        let out = scope.spawn(|| collect(stdout, control, &log));
        let err = scope.spawn(|| collect(stderr, control, &log));
        let status = wait(&mut child, control)?;
        for reader in [out, err] {
            reader
                .join()
                .map_err(|_| std::io::Error::other("a Blender log reader stopped"))??;
        }
        Ok(status)
    })?;
    let log = log.into_inner().unwrap_or_else(PoisonError::into_inner);
    let ended = match status {
        Some(status) => Ended::Exited(status),
        None => Ended::Stopped(control.stop_reason().ok_or_else(|| {
            std::io::Error::other("Blender was stopped, but the job was neither cancelled nor late")
        })?),
    };
    Ok((ended, log))
}

fn collect(
    input: impl Read,
    control: &JobControl,
    log: &Mutex<Vec<String>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(input);
    let mut bytes = Vec::new();
    // Blender prints paths and add-on messages that need not be UTF-8.
    while reader.read_until(b'\n', &mut bytes)? > 0 {
        let line = String::from_utf8_lossy(&bytes).trim_end().to_owned();
        bytes.clear();
        control.record(line.clone());
        let mut lines = log.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() < MAX_LOG_LINES {
            lines.push(line);
        }
    }
    Ok(())
}

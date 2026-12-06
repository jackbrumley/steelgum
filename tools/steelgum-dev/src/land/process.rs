//! Whether the process behind a claim still runs, so a lock or ticket that a
//! crashed landing left behind is found and taken over.
//!
//! Linux reads `/proc/PID/stat`, which also gives the start time, so a
//! process ID the system has since given to another process is not mistaken
//! for the holder. Windows asks `tasklist`; other systems ask `kill -0`.
//! Neither reports a start time here, so a reused process ID there looks
//! alive and land keeps waiting: the safe side.

use std::process::{Command, Stdio};

use steelgum_platform::error_chain::ErrorChain;

use super::claim::Claim;
use super::flow::Failure;

/// The seam the lock and queue use, so tests decide which processes live.
pub trait Processes {
    fn running(&self, claim: &Claim) -> Result<bool, Failure>;
}

/// The real processes on this machine.
pub struct System;

impl Processes for System {
    fn running(&self, claim: &Claim) -> Result<bool, Failure> {
        let Some(current) = probe(claim.pid)? else {
            return Ok(false);
        };
        Ok(match (claim.process_start, current) {
            (Some(recorded), Some(now)) => recorded == now,
            _ => true,
        })
    }
}

/// The start time of `pid` where the platform reports one.
pub fn start_of(pid: u32) -> Result<Option<u64>, Failure> {
    Ok(probe(pid)?.flatten())
}

/// `None` when `pid` is not running, else its start time where known.
fn probe(pid: u32) -> Result<Option<Option<u64>>, Failure> {
    if cfg!(target_os = "linux") {
        probe_linux(pid)
    } else if cfg!(windows) {
        probe_windows(pid)
    } else {
        probe_posix(pid)
    }
}

/// Field 22 of `/proc/PID/stat` is the start time in clock ticks after boot.
/// The command name in field 2 may hold spaces, so split after its `)`.
fn probe_linux(pid: u32) -> Result<Option<Option<u64>>, Failure> {
    let path = format!("/proc/{pid}/stat");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not read {path}: {}", ErrorChain(&error)).into()),
    };
    let fields = text
        .rfind(')')
        .and_then(|end| text.get(end + 2..))
        .ok_or_else(|| format!("{path} has no command name"))?;
    let start = fields
        .split_whitespace()
        .nth(19)
        .ok_or_else(|| format!("{path} has no start time"))?
        .parse::<u64>()
        .map_err(|error| {
            format!(
                "{path} has an unreadable start time: {}",
                ErrorChain(&error)
            )
        })?;
    Ok(Some(Some(start)))
}

fn probe_windows(pid: u32) -> Result<Option<Option<u64>>, Failure> {
    let output = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| {
            format!(
                "Could not run tasklist to find process {pid}: {}",
                ErrorChain(&error)
            )
        })?;
    if !output.status.success() {
        return Err(format!("tasklist failed while looking for process {pid}").into());
    }
    let listed = format!("\"{pid}\"");
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text
        .lines()
        .any(|line| line.split(',').nth(1) == Some(&listed))
        .then_some(None))
}

fn probe_posix(pid: u32) -> Result<Option<Option<u64>>, Failure> {
    let status = Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(Stdio::null())
        .status()
        .map_err(|error| {
            format!(
                "Could not run kill -0 to find process {pid}: {}",
                ErrorChain(&error)
            )
        })?;
    Ok(status.success().then_some(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(pid: u32, process_start: Option<u64>) -> Claim {
        Claim {
            pid,
            process_start,
            branch: "b".into(),
            started: "t".into(),
        }
    }

    #[test]
    fn this_process_runs_and_a_reused_id_does_not() {
        let own = Claim::own("b").unwrap();
        assert!(System.running(&own).unwrap());
        if let Some(start) = own.process_start {
            let reused = claim(own.pid, Some(start + 1));
            assert!(!System.running(&reused).unwrap());
        }
    }

    #[test]
    fn a_finished_process_is_not_running() {
        let mut child = Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/C", "exit"][..]
            } else {
                &[]
            })
            .spawn()
            .unwrap();
        let pid = child.id();
        child.wait().unwrap();
        assert!(!System.running(&claim(pid, None)).unwrap());
    }
}

//! The order in which waiting landings take the lock: first come, first
//! served. Each waiting landing holds a ticket in the queue folder beside
//! the lock. A ticket's file name is its arrival time in nanoseconds and its
//! process ID, both zero-padded, so names sort in arrival order and the
//! process behind an unreadable ticket is still known:
//!
//! ```text
//! .git/steelgum-land-queue/00000000000001796467330123456789-0000004120.json
//! ```
//!
//! Only the earliest live ticket may take the lock. A ticket whose process
//! has ended is removed by whoever finds it, with a notice.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use steelgum_platform::error_chain::ErrorChain;

use super::claim::{self, Claim, Found};
use super::flow::Failure;
use super::process::Processes;

const TICKET_EXTENSION: &str = "json";

pub struct Queue {
    folder: PathBuf,
}

/// A place in the queue. Dropping it leaves the queue.
#[derive(Debug)]
pub struct Ticket {
    path: PathBuf,
    name: String,
}

/// A live ticket ahead of ours.
#[derive(Debug, Clone, PartialEq)]
pub enum Ahead {
    Claim(Claim),
    /// A ticket this revision cannot read, from a process that still runs.
    Unreadable {
        pid: u32,
    },
}

impl Ahead {
    pub fn describe(&self) -> String {
        match self {
            Self::Claim(claim) => claim.describe(),
            Self::Unreadable { pid } => format!("pid {pid} (a ticket this cargo dev cannot read)"),
        }
    }
}

impl Queue {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// How many tickets wait in the queue, live or not.
    pub fn waiting(&self) -> Result<usize, Failure> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(error) => return Err(error.into()),
        };
        let mut count = 0;
        for entry in entries {
            if ticket_pid(&entry?.file_name().to_string_lossy()).is_some() {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Join the queue now.
    pub fn join(&self, claim: &Claim) -> Result<Ticket, Failure> {
        let arrival = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        self.join_at(arrival, claim)
    }

    /// Join the queue at `arrival`, in nanoseconds since the Unix epoch.
    pub fn join_at(&self, arrival: u128, claim: &Claim) -> Result<Ticket, Failure> {
        fs::create_dir_all(&self.folder).map_err(|error| {
            format!(
                "Could not create the landing queue {}: {}",
                self.folder.display(),
                ErrorChain(&error)
            )
        })?;
        let name = format!("{arrival:032}-{:010}.{TICKET_EXTENSION}", claim.pid);
        let path = self.folder.join(&name);
        if !claim::create(&path, claim)? {
            return Err(format!("A ticket named {} is already queued", path.display()).into());
        }
        Ok(Ticket { path, name })
    }

    /// The live tickets that arrived before `ticket`, earliest first. Tickets
    /// of processes that have ended are removed on the way.
    pub fn ahead(&self, ticket: &Ticket, processes: &dyn Processes) -> Result<Vec<Ahead>, Failure> {
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.folder)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if ticket_pid(&name).is_some() && name < ticket.name {
                names.push(name);
            }
        }
        names.sort();
        let mut ahead = Vec::new();
        for name in names {
            let path = self.folder.join(&name);
            let pid = ticket_pid(&name).ok_or("a ticket name lost its process ID")?;
            let (live, entry) = match claim::read(&path)? {
                Found::Missing => continue,
                Found::Claim(claim) => (processes.running(&claim)?, Ahead::Claim(claim)),
                Found::Unreadable { .. } => {
                    let unknown = Claim {
                        pid,
                        process_start: None,
                        branch: String::new(),
                        started: String::new(),
                    };
                    (processes.running(&unknown)?, Ahead::Unreadable { pid })
                }
            };
            if live {
                ahead.push(entry);
            } else {
                remove_dead(&path, &entry)?;
            }
        }
        Ok(ahead)
    }
}

fn remove_dead(path: &Path, entry: &Ahead) -> Result<(), Failure> {
    steelgum_platform::log::warn(format!(
        "Removed a queued landing whose process has ended: {}",
        entry.describe()
    ));
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(format!(
            "Could not remove {}: {}",
            path.display(),
            ErrorChain(&error)
        )
        .into()),
        _ => Ok(()),
    }
}

/// The process ID in a ticket file name, or `None` for any other file.
fn ticket_pid(name: &str) -> Option<u32> {
    let stem = name.strip_suffix(&format!(".{TICKET_EXTENSION}"))?;
    let (arrival, pid) = stem.split_once('-')?;
    let digits =
        |text: &str, length| text.len() == length && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(arrival, 32) || !digits(pid, 10) {
        return None;
    }
    pid.parse().ok()
}

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            steelgum_platform::log::error(format!(
                "Could not leave the landing queue: {} {}",
                self.path.display(),
                ErrorChain(&error)
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_ticket_names() {
        let name = format!("{:032}-{:010}.json", 17, 4120);
        assert_eq!(ticket_pid(&name), Some(4120));
        assert_eq!(ticket_pid("17-4120.json"), None);
        assert_eq!(ticket_pid(&name.replace(".json", ".draft-4120")), None);
    }
}

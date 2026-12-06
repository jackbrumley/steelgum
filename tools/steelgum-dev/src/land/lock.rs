//! The landing lock: one landing at a time moves `dev`, and the others wait
//! their turn in arrival order.
//!
//! The lock is `.git/steelgum-land.lock`, holding the holder's [`Claim`].
//! Waiting landings queue in `.git/steelgum-land-queue/` ([`Queue`]). The
//! lifecycle is [`LockState`]:
//!
//! ```text
//! Waiting --(lock free and first in the queue)--> Held --(release)--> Released
//!    |  ^
//!    |  '--(holder gone, but another landing is ahead)
//!    '--(holder's process has ended, first in the queue)--> Stale --> Held
//! ```
//!
//! Only the first live ticket takes a free or stale lock, so two waiters
//! never race for it. Checks never take this lock: they never move `dev`.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use steelgum_platform::error_chain::ErrorChain;

use super::claim::{self, Claim, Found};
use super::flow::Failure;
use super::process::Processes;
use super::queue::{Ahead, Queue, Ticket};

/// How long a waiting landing sleeps between looks at the lock.
pub const POLL: Duration = Duration::from_secs(2);

/// What stops a waiting landing from taking the lock.
#[derive(Debug, Clone, PartialEq)]
pub enum Blocker {
    /// Just joined the queue and has not looked at the lock yet.
    Arrived,
    /// A running landing holds the lock.
    Holder(Claim),
    /// The lock holds something this revision cannot read, such as the bare
    /// process ID older revisions wrote. Its writer removes it when it ends.
    Unreadable { problem: String, text: String },
    /// The lock is free or stale, but earlier arrivals go first.
    Queue { first: Ahead, count: usize },
}

impl Blocker {
    pub fn describe(&self) -> String {
        match self {
            Self::Arrived => "not looked at yet".into(),
            Self::Holder(claim) => format!("held by {}", claim.describe()),
            Self::Unreadable { problem, text } => format!(
                "held by a writer this cargo dev cannot identify ({problem}): {:?}. \
                 It waits until that landing removes the file",
                text.trim()
            ),
            Self::Queue { first, count } => {
                format!(
                    "{count} earlier landing(s) queued; next is {}",
                    first.describe()
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum LockState {
    Waiting(Blocker),
    /// The holder's process has ended and this landing is next: the
    /// next step removes the old claim and takes the lock.
    Stale(Claim),
    Held,
    Released,
}

/// Whether a landing that finds the lock taken waits its turn or stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wait {
    Queue,
    /// `--no-wait`: stop at once when another landing is ahead.
    FailFast,
}

/// A lock's files: its name in messages, the lock and the queue folder.
pub struct LockFiles {
    /// "landing lock" or "fetch lock".
    pub name: &'static str,
    pub path: PathBuf,
    pub queue: Queue,
}

/// A request for one of land's locks: the landing lock, or the short fetch
/// lock that keeps fetches from `origin` apart.
pub struct LandLock<'processes> {
    name: &'static str,
    path: PathBuf,
    queue: Queue,
    ticket: Option<Ticket>,
    claim: Claim,
    state: LockState,
    processes: &'processes dyn Processes,
}

impl<'processes> LandLock<'processes> {
    /// Join the queue for the lock at `path`, with tickets in `queue`.
    pub fn join(
        files: LockFiles,
        claim: Claim,
        processes: &'processes dyn Processes,
    ) -> Result<Self, Failure> {
        let ticket = files.queue.join(&claim)?;
        Ok(Self::with_ticket(files, ticket, claim, processes))
    }

    /// A lock request with a ticket already in the queue.
    pub fn with_ticket(
        files: LockFiles,
        ticket: Ticket,
        claim: Claim,
        processes: &'processes dyn Processes,
    ) -> Self {
        Self {
            name: files.name,
            path: files.path,
            queue: files.queue,
            ticket: Some(ticket),
            claim,
            state: LockState::Waiting(Blocker::Arrived),
            processes,
        }
    }

    #[cfg(test)]
    pub fn state(&self) -> &LockState {
        &self.state
    }

    /// Take one step through the lifecycle and return the new state.
    pub fn step(&mut self) -> Result<&LockState, Failure> {
        self.state = match &self.state {
            LockState::Waiting(_) => self.look()?,
            LockState::Stale(stale) => {
                let stale = stale.clone();
                self.take_over(&stale)?
            }
            LockState::Held => LockState::Held,
            LockState::Released => LockState::Released,
        };
        Ok(&self.state)
    }

    /// Wait until the lock is held, printing who holds it whenever that
    /// changes. Stops on Ctrl+C or, with [`Wait::FailFast`], at the first wait.
    pub fn acquire(
        &mut self,
        wait: Wait,
        interrupted: &AtomicBool,
        poll: Duration,
    ) -> Result<(), Failure> {
        let began = Instant::now();
        let mut reported: Option<Blocker> = None;
        loop {
            match self.step()?.clone() {
                LockState::Held => break,
                LockState::Released => {
                    return Err(format!("The {} was already released", self.name).into());
                }
                LockState::Stale(_) => continue,
                LockState::Waiting(blocker) => {
                    if wait == Wait::FailFast {
                        return Err(format!(
                            "The {} {} is {}. Run without --no-wait to queue.",
                            self.name,
                            self.path.display(),
                            blocker.describe()
                        )
                        .into());
                    }
                    if reported.as_ref() != Some(&blocker) {
                        steelgum_platform::log::info(format!(
                            "Waiting for the {}: {}.",
                            self.name,
                            blocker.describe()
                        ));
                        reported = Some(blocker);
                    }
                }
            }
            if interrupted.load(Ordering::Relaxed) {
                return Err(format!("Interrupted while waiting for the {}.", self.name).into());
            }
            thread::sleep(poll);
        }
        if reported.is_some() {
            steelgum_platform::log::info(format!(
                "Took the {} after {} s.",
                self.name,
                began.elapsed().as_secs()
            ));
        }
        Ok(())
    }

    /// The lock is waiting: see who holds it and who is ahead.
    fn look(&mut self) -> Result<LockState, Failure> {
        let ticket = self
            .ticket
            .as_ref()
            .ok_or("A waiting lock has no queue ticket")?;
        let ahead = self.queue.ahead(ticket, self.processes)?;
        let queued = |ahead: Vec<Ahead>| {
            let count = ahead.len();
            ahead
                .into_iter()
                .next()
                .map(|first| LockState::Waiting(Blocker::Queue { first, count }))
        };
        match claim::read(&self.path)? {
            Found::Claim(holder) if self.processes.running(&holder)? => {
                Ok(LockState::Waiting(Blocker::Holder(holder)))
            }
            Found::Claim(holder) => Ok(queued(ahead).unwrap_or(LockState::Stale(holder))),
            Found::Unreadable { problem, text } => {
                Ok(LockState::Waiting(Blocker::Unreadable { problem, text }))
            }
            Found::Missing => match queued(ahead) {
                Some(waiting) => Ok(waiting),
                None => self.take(),
            },
        }
    }

    /// Create the lock; another process may have just created it.
    fn take(&mut self) -> Result<LockState, Failure> {
        if !claim::create(&self.path, &self.claim)? {
            return self.look();
        }
        // Holding the lock means this landing has left the queue.
        self.ticket = None;
        Ok(LockState::Held)
    }

    /// Remove a dead holder's claim, if it is still the one found, and take the lock.
    fn take_over(&mut self, stale: &Claim) -> Result<LockState, Failure> {
        if claim::read(&self.path)? == Found::Claim(stale.clone()) {
            steelgum_platform::log::warn(format!(
                "Took over the {} {} from {}, whose process has ended.",
                self.name,
                self.path.display(),
                stale.describe()
            ));
            remove(&self.path)?;
        }
        self.take()
    }

    /// Release a held lock. Releasing twice, or a lock never held, does nothing.
    pub fn release(&mut self) -> Result<(), Failure> {
        if self.state != LockState::Held {
            return Ok(());
        }
        self.state = LockState::Released;
        match claim::read(&self.path)? {
            Found::Claim(holder) if holder == self.claim => remove(&self.path),
            found => Err(format!(
                "The {} {} no longer names this process ({found:?}), so it was left in place",
                self.name,
                self.path.display()
            )
            .into()),
        }
    }
}

fn remove(path: &std::path::Path) -> Result<(), Failure> {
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

impl Drop for LandLock<'_> {
    fn drop(&mut self) {
        if let Err(error) = self.release() {
            steelgum_platform::log::error(format!(
                "Could not release the {}: {}",
                self.name,
                ErrorChain(&*error)
            ));
        }
    }
}

#[cfg(test)]
#[path = "lock_tests.rs"]
mod tests;

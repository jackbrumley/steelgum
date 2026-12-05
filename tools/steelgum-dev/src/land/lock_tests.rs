use std::cell::RefCell;
use std::collections::HashSet;
use std::path::Path;

use super::*;

/// Processes as a set of live process IDs.
struct FakeProcesses {
    live: RefCell<HashSet<u32>>,
}

impl FakeProcesses {
    fn new(live: &[u32]) -> Self {
        Self {
            live: RefCell::new(live.iter().copied().collect()),
        }
    }

    fn end(&self, pid: u32) {
        self.live.borrow_mut().remove(&pid);
    }
}

impl Processes for FakeProcesses {
    fn running(&self, claim: &Claim) -> Result<bool, Failure> {
        Ok(self.live.borrow().contains(&claim.pid))
    }
}

/// A temporary Git-folder stand-in holding the lock and the queue.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("steelgum-land-lock-{name}-{}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn lock(&self) -> PathBuf {
        self.0.join("steelgum-land.lock")
    }

    fn queue(&self) -> Queue {
        Queue::new(self.0.join("steelgum-land-queue"))
    }

    fn tickets(&self) -> usize {
        fs::read_dir(self.0.join("steelgum-land-queue"))
            .unwrap()
            .count()
    }

    /// A landing by `pid` that arrived at `arrival`.
    fn waiter<'p>(&self, pid: u32, arrival: u128, processes: &'p FakeProcesses) -> LandLock<'p> {
        let claim = claim(pid);
        let ticket = self.queue().join_at(arrival, &claim).unwrap();
        LandLock::with_ticket(
            LockFiles {
                name: "landing lock",
                path: self.lock(),
                queue: self.queue(),
            },
            ticket,
            claim,
            processes,
        )
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn claim(pid: u32) -> Claim {
    Claim {
        pid,
        process_start: None,
        branch: format!("branch-{pid}"),
        started: "2026-12-05T10:00:00.000Z".into(),
    }
}

fn holder(path: &Path) -> Option<u32> {
    match claim::read(path).unwrap() {
        Found::Claim(claim) => Some(claim.pid),
        _ => None,
    }
}

#[test]
fn waiters_take_the_lock_in_arrival_order_whatever_order_they_look() {
    let folder = Folder::new("order");
    let processes = FakeProcesses::new(&[1, 2, 3]);
    let mut first = folder.waiter(1, 100, &processes);
    let mut second = folder.waiter(2, 200, &processes);
    let mut third = folder.waiter(3, 300, &processes);

    // The latest arrival looks first, but the earlier ones go first.
    assert!(matches!(
        third.step().unwrap(),
        LockState::Waiting(Blocker::Queue { count: 2, first: Ahead::Claim(next) }) if next.pid == 1
    ));
    assert!(matches!(
        second.step().unwrap(),
        LockState::Waiting(Blocker::Queue { count: 1, .. })
    ));
    assert_eq!(first.step().unwrap(), &LockState::Held);
    assert_eq!(holder(&folder.lock()), Some(1));
    assert_eq!(
        second.step().unwrap(),
        &LockState::Waiting(Blocker::Holder(claim(1)))
    );

    first.release().unwrap();
    assert_eq!(first.state(), &LockState::Released);
    assert!(matches!(
        third.step().unwrap(),
        LockState::Waiting(Blocker::Queue { count: 1, .. })
    ));
    assert_eq!(second.step().unwrap(), &LockState::Held);
    assert_eq!(
        third.step().unwrap(),
        &LockState::Waiting(Blocker::Holder(claim(2)))
    );
    drop(second);
    assert_eq!(third.step().unwrap(), &LockState::Held);
    drop(third);
    assert_eq!(holder(&folder.lock()), None);
    drop(first);
    assert_eq!(folder.tickets(), 0, "every ticket leaves the queue");
}

#[test]
fn the_first_waiter_takes_over_a_stale_lock_and_later_ones_keep_waiting() {
    let folder = Folder::new("stale");
    let processes = FakeProcesses::new(&[1, 2]);
    let crashed = claim(9);
    assert!(claim::create(&folder.lock(), &crashed).unwrap());
    let mut first = folder.waiter(1, 100, &processes);
    let mut second = folder.waiter(2, 200, &processes);

    assert!(matches!(
        second.step().unwrap(),
        LockState::Waiting(Blocker::Queue { .. })
    ));
    assert_eq!(first.step().unwrap(), &LockState::Stale(crashed.clone()));
    assert_eq!(
        holder(&folder.lock()),
        Some(9),
        "a stale lock stays until taken over"
    );
    assert_eq!(first.step().unwrap(), &LockState::Held);
    assert_eq!(holder(&folder.lock()), Some(1));

    // The holder crashes in turn: the next waiter takes over from it.
    processes.end(1);
    assert_eq!(second.step().unwrap(), &LockState::Stale(claim(1)));
    assert_eq!(second.step().unwrap(), &LockState::Held);
    assert_eq!(holder(&folder.lock()), Some(2));
    assert!(
        first.release().is_err(),
        "a holder that lost its lock never removes the new holder's claim"
    );
    assert_eq!(holder(&folder.lock()), Some(2));
}

#[test]
fn tickets_of_ended_processes_leave_the_queue() {
    let folder = Folder::new("dead-ticket");
    let processes = FakeProcesses::new(&[1]);
    let ended = folder.queue().join_at(50, &claim(8)).unwrap();
    let mut waiter = folder.waiter(1, 100, &processes);
    assert_eq!(waiter.step().unwrap(), &LockState::Held);
    assert_eq!(
        folder.tickets(),
        0,
        "the ended ticket is removed and ours left"
    );
    drop(ended);
}

#[test]
fn an_unreadable_lock_is_waited_on_not_removed() {
    let folder = Folder::new("unreadable");
    let processes = FakeProcesses::new(&[1]);
    fs::write(folder.lock(), "4120\n").unwrap();
    let mut waiter = folder.waiter(1, 100, &processes);
    assert!(matches!(
        waiter.step().unwrap(),
        LockState::Waiting(Blocker::Unreadable { text, .. }) if text == "4120\n"
    ));
    assert_eq!(fs::read_to_string(folder.lock()).unwrap(), "4120\n");
}

#[test]
fn no_wait_stops_at_once_and_leaves_the_queue() {
    let folder = Folder::new("no-wait");
    let processes = FakeProcesses::new(&[1, 2]);
    let mut holding = folder.waiter(1, 100, &processes);
    holding.step().unwrap();
    let mut waiter = folder.waiter(2, 200, &processes);
    let stopped = AtomicBool::new(false);
    let problem = waiter
        .acquire(Wait::FailFast, &stopped, Duration::ZERO)
        .unwrap_err()
        .to_string();
    assert!(problem.contains("held by pid 1 (branch-1"), "{problem}");
    assert!(problem.contains("--no-wait"), "{problem}");
    drop(waiter);
    assert_eq!(folder.tickets(), 0);
}

#[test]
fn an_interrupt_stops_the_wait_and_leaves_the_queue() {
    let folder = Folder::new("interrupt");
    let processes = FakeProcesses::new(&[1, 2]);
    let mut holding = folder.waiter(1, 100, &processes);
    holding.step().unwrap();
    let mut waiter = folder.waiter(2, 200, &processes);
    let interrupted = AtomicBool::new(true);
    let problem = waiter
        .acquire(Wait::Queue, &interrupted, Duration::ZERO)
        .unwrap_err()
        .to_string();
    assert!(problem.starts_with("Interrupted"), "{problem}");
    drop(waiter);
    assert_eq!(folder.tickets(), 0);
    assert_eq!(holder(&folder.lock()), Some(1));
}

#[test]
fn acquire_waits_for_the_holder_then_takes_the_lock() {
    let folder = Folder::new("acquire");
    let processes = FakeProcesses::new(&[2]);
    // The holder's process ends while the waiter waits.
    assert!(claim::create(&folder.lock(), &claim(1)).unwrap());
    let mut waiter = folder.waiter(2, 200, &processes);
    waiter
        .acquire(Wait::Queue, &AtomicBool::new(false), Duration::ZERO)
        .unwrap();
    assert_eq!(waiter.state(), &LockState::Held);
    assert_eq!(holder(&folder.lock()), Some(2));
}

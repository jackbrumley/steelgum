//! The landing flow as a state machine over two seams: [`Git`] for the
//! repository and [`Checks`] for verification and the desktop build. The
//! real implementations live in `land::repository`; the tests use fakes.

use std::error::Error;
use std::path::PathBuf;

use super::conflicts::ConflictReport;
use super::game_advance::GameAdvance;
use super::game_audit::GameAudit;

pub type Failure = Box<dyn Error>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Rebase and verify, then move `dev`; push only when `push` is set.
    Land { push: bool },
    /// Rebase and verify without moving `dev`.
    Check,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub branch: String,
    pub mode: Mode,
    pub verify: bool,
}

/// The main checkout's branch and the tracked files it has changed.
#[derive(Debug, Clone, PartialEq)]
pub struct MainCheckout {
    pub branch: Option<String>,
    pub changed: Vec<String>,
}

pub enum Rebase {
    Clean { tip: String },
    Conflict(ConflictReport),
}

pub trait Git {
    fn main_checkout(&mut self) -> Result<MainCheckout, Failure>;
    /// Fetch `origin` and return its `dev` commit, or `None` without one.
    fn fetch(&mut self) -> Result<Option<String>, Failure>;
    fn commit(&mut self, revision: &str) -> Result<Option<String>, Failure>;
    fn is_ancestor(&mut self, ancestor: &str, descendant: &str) -> Result<bool, Failure>;
    /// Rebase `tip` onto `onto` in the temporary worktree. A conflict aborts
    /// the rebase before returning.
    fn rebase(&mut self, tip: &str, onto: &str) -> Result<Rebase, Failure>;
    /// One line per commit in `base..tip`, oldest first.
    fn commits(&mut self, base: &str, tip: &str) -> Result<Vec<String>, Failure>;
    /// Fast-forward `dev` in the main checkout. Never rewrites it.
    fn fast_forward_dev(&mut self, to: &str) -> Result<(), Failure>;
    fn push_dev(&mut self) -> Result<(), Failure>;
    /// Fast-forward each paired game's own branch to the `--with-game`
    /// branch it was verified with. A game that cannot move is reported in
    /// its [`GameAdvance`], never as an error: `dev` has already moved.
    fn advance_games(&mut self) -> Result<Vec<GameAdvance>, Failure>;
    /// Push the games `advance_games` moved.
    fn push_games(&mut self, games: Vec<GameAdvance>) -> Result<Vec<GameAdvance>, Failure>;
}

#[derive(Debug, Clone, PartialEq)]
pub struct VerifyRun {
    pub passed: bool,
    pub log: PathBuf,
}

pub trait Checks {
    /// Run the candidate's game audit on each paired game beside it.
    fn audit_games(&mut self) -> Result<Vec<GameAudit>, Failure>;
    /// Run the full verification on the rebased commit in the temporary worktree.
    fn verify(&mut self, tip: &str) -> Result<VerifyRun, Failure>;
    /// Build the desktop app in the main checkout; `true` when it built.
    fn build(&mut self) -> Result<bool, Failure>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verification {
    Passed { log: PathBuf },
    Skipped,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Nothing changed: the reason says what to fix.
    Refused(String),
    NothingToLand {
        dev: String,
    },
    Conflict(ConflictReport),
    /// A paired game fails the candidate's audit; `audits` holds every game's.
    AuditFailed {
        commits: Vec<String>,
        audits: Vec<GameAudit>,
    },
    VerifyFailed {
        commits: Vec<String>,
        log: PathBuf,
    },
    Checked {
        commits: Vec<String>,
        tip: String,
        audits: Vec<GameAudit>,
        verification: Verification,
    },
    Landed {
        commits: Vec<String>,
        dev: String,
        audits: Vec<GameAudit>,
        verification: Verification,
        built: bool,
        pushed: bool,
        /// Each `--with-game` game's own branch, moved to the verified commit.
        games: Vec<GameAdvance>,
    },
}

impl Outcome {
    pub fn succeeded(&self) -> bool {
        match self {
            Self::NothingToLand { .. } | Self::Checked { .. } => true,
            Self::Landed { built, games, .. } => *built && !games.iter().any(GameAdvance::failed),
            Self::Refused(_)
            | Self::Conflict(_)
            | Self::AuditFailed { .. }
            | Self::VerifyFailed { .. } => false,
        }
    }
}

/// Where a landing is up to. Each step moves to the next state or finishes.
#[derive(Debug, PartialEq)]
pub enum State {
    Start,
    /// `base` is the `dev` commit to land on, `tip` the branch commit.
    Synced {
        base: String,
        tip: String,
    },
    Rebased {
        base: String,
        tip: String,
        commits: Vec<String>,
    },
    /// Every paired game passed the candidate's audit.
    Audited {
        base: String,
        tip: String,
        commits: Vec<String>,
        audits: Vec<GameAudit>,
    },
    Verified {
        base: String,
        tip: String,
        commits: Vec<String>,
        audits: Vec<GameAudit>,
        verification: Verification,
    },
    FastForwarded {
        tip: String,
        commits: Vec<String>,
        audits: Vec<GameAudit>,
        verification: Verification,
    },
    Finished(Outcome),
}

pub fn run(
    request: &Request,
    git: &mut dyn Git,
    checks: &mut dyn Checks,
) -> Result<Outcome, Failure> {
    let mut state = State::Start;
    loop {
        state = match state {
            State::Finished(outcome) => return Ok(outcome),
            state => step(state, request, git, checks)?,
        };
    }
}

pub fn step(
    state: State,
    request: &Request,
    git: &mut dyn Git,
    checks: &mut dyn Checks,
) -> Result<State, Failure> {
    match state {
        State::Start => sync(request, git),
        State::Synced { base, tip } => rebase(git, base, &tip),
        State::Rebased { base, tip, commits } => audit(checks, base, tip, commits),
        State::Audited {
            base,
            tip,
            commits,
            audits,
        } => verify(request, checks, base, tip, commits, audits),
        State::Verified {
            base,
            tip,
            commits,
            audits,
            verification,
        } => fast_forward(git, &base, tip, commits, audits, verification),
        State::FastForwarded {
            tip,
            commits,
            audits,
            verification,
        } => {
            // dev has moved: the games' own branches follow at once, so
            // they never stay red against it.
            let mut games = git.advance_games()?;
            let built = checks.build()?;
            let push = matches!(request.mode, Mode::Land { push: true }) && built;
            if push {
                git.push_dev()?;
                games = git.push_games(games)?;
            }
            Ok(State::Finished(Outcome::Landed {
                commits,
                dev: tip,
                audits,
                verification,
                built,
                pushed: push,
                games,
            }))
        }
        State::Finished(outcome) => Ok(State::Finished(outcome)),
    }
}

fn refuse(reason: impl Into<String>) -> Result<State, Failure> {
    Ok(State::Finished(Outcome::Refused(reason.into())))
}

/// Why the main checkout cannot take a fast-forward of `dev`, if it cannot.
fn main_checkout_problem(git: &mut dyn Git) -> Result<Option<String>, Failure> {
    let checkout = git.main_checkout()?;
    if checkout.branch.as_deref() != Some("dev") {
        let current = match checkout.branch {
            Some(branch) => branch,
            None => "a detached HEAD".into(),
        };
        return Ok(Some(format!(
            "The main checkout has {current} checked out. Land moves dev there, so check out dev first."
        )));
    }
    if !checkout.changed.is_empty() {
        return Ok(Some(format!(
            "The main checkout has uncommitted changes to tracked files, so dev cannot move \
             under them. Commit or set them aside first:\n  {}",
            checkout.changed.join("\n  ")
        )));
    }
    Ok(None)
}

fn sync(request: &Request, git: &mut dyn Git) -> Result<State, Failure> {
    let landing = matches!(request.mode, Mode::Land { .. });
    if landing && let Some(problem) = main_checkout_problem(git)? {
        return refuse(problem);
    }
    let remote_dev = git.fetch()?;
    let Some(mut base) = git.commit("dev")? else {
        return refuse("This repository has no dev branch.");
    };
    if let Some(remote) = remote_dev
        && !git.is_ancestor(&remote, &base)?
    {
        if !git.is_ancestor(&base, &remote)? {
            return refuse(
                "dev and origin/dev have diverged. Reconcile them by hand; land never rewrites dev.",
            );
        }
        if landing {
            git.fast_forward_dev(&remote)?;
        }
        base = remote;
    }
    let Some(tip) = git.commit(&request.branch)? else {
        return refuse(format!(
            "There is no branch or commit named {}.",
            request.branch
        ));
    };
    if git.is_ancestor(&tip, &base)? {
        return Ok(State::Finished(Outcome::NothingToLand { dev: base }));
    }
    Ok(State::Synced { base, tip })
}

fn rebase(git: &mut dyn Git, base: String, tip: &str) -> Result<State, Failure> {
    match git.rebase(tip, &base)? {
        Rebase::Conflict(report) => Ok(State::Finished(Outcome::Conflict(report))),
        Rebase::Clean { tip } if tip == base => {
            Ok(State::Finished(Outcome::NothingToLand { dev: base }))
        }
        Rebase::Clean { tip } => {
            let commits = git.commits(&base, &tip)?;
            Ok(State::Rebased { base, tip, commits })
        }
    }
}

/// The game audit runs even with `--skip-verify`: it takes seconds, and a
/// game whose ledger the candidate fails goes red as soon as `dev` moves.
fn audit(
    checks: &mut dyn Checks,
    base: String,
    tip: String,
    commits: Vec<String>,
) -> Result<State, Failure> {
    let audits = checks.audit_games()?;
    if audits.iter().any(GameAudit::failed) {
        return Ok(State::Finished(Outcome::AuditFailed { commits, audits }));
    }
    Ok(State::Audited {
        base,
        tip,
        commits,
        audits,
    })
}

fn verify(
    request: &Request,
    checks: &mut dyn Checks,
    base: String,
    tip: String,
    commits: Vec<String>,
    audits: Vec<GameAudit>,
) -> Result<State, Failure> {
    let verification = if request.verify {
        let run = checks.verify(&tip)?;
        if !run.passed {
            return Ok(State::Finished(Outcome::VerifyFailed {
                commits,
                log: run.log,
            }));
        }
        Verification::Passed { log: run.log }
    } else {
        Verification::Skipped
    };
    if request.mode == Mode::Check {
        return Ok(State::Finished(Outcome::Checked {
            commits,
            tip,
            audits,
            verification,
        }));
    }
    Ok(State::Verified {
        base,
        tip,
        commits,
        audits,
        verification,
    })
}

fn fast_forward(
    git: &mut dyn Git,
    base: &str,
    tip: String,
    commits: Vec<String>,
    audits: Vec<GameAudit>,
    verification: Verification,
) -> Result<State, Failure> {
    // Verification can take a while: check nothing moved under it.
    if let Some(problem) = main_checkout_problem(git)? {
        return refuse(problem);
    }
    let current = git.commit("dev")?;
    if current.as_deref() != Some(base) {
        return refuse(format!(
            "dev moved from {base} during verification. Run land again to rebase onto the new dev."
        ));
    }
    git.fast_forward_dev(&tip)?;
    Ok(State::FastForwarded {
        tip,
        commits,
        audits,
        verification,
    })
}

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;

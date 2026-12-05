use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::*;
use crate::land::conflicts::{ConflictFile, ConflictKind};

/// A repository as plain data. Commits are strings; ancestry is a set of
/// (ancestor, descendant) pairs.
struct FakeGit {
    branch: Option<String>,
    changed: Vec<String>,
    refs: HashMap<String, String>,
    remote_dev: Option<String>,
    ancestry: HashSet<(String, String)>,
    rebase: Option<Rebase>,
    /// `dev` as `fast_forward_dev` sees it during verification, when another
    /// agent moved it.
    moved_dev: Option<String>,
    calls: Vec<String>,
}

impl FakeGit {
    fn new() -> Self {
        Self {
            branch: Some("dev".into()),
            changed: Vec::new(),
            refs: HashMap::from([("dev".into(), "d1".into()), ("feature".into(), "f1".into())]),
            remote_dev: None,
            ancestry: HashSet::new(),
            rebase: Some(Rebase::Clean { tip: "r2".into() }),
            moved_dev: None,
            calls: Vec::new(),
        }
    }

    fn ancestor(mut self, ancestor: &str, descendant: &str) -> Self {
        self.ancestry.insert((ancestor.into(), descendant.into()));
        self
    }
}

impl Git for FakeGit {
    fn main_checkout(&mut self) -> Result<MainCheckout, Failure> {
        self.calls.push("main_checkout".into());
        if let Some(moved) = self.moved_dev.take() {
            self.refs.insert("dev".into(), moved);
        }
        Ok(MainCheckout {
            branch: self.branch.clone(),
            changed: self.changed.clone(),
        })
    }
    fn fetch(&mut self) -> Result<Option<String>, Failure> {
        self.calls.push("fetch".into());
        Ok(self.remote_dev.clone())
    }
    fn commit(&mut self, revision: &str) -> Result<Option<String>, Failure> {
        Ok(self.refs.get(revision).cloned())
    }
    fn is_ancestor(&mut self, ancestor: &str, descendant: &str) -> Result<bool, Failure> {
        Ok(ancestor == descendant
            || self
                .ancestry
                .contains(&(ancestor.into(), descendant.into())))
    }
    fn rebase(&mut self, tip: &str, onto: &str) -> Result<Rebase, Failure> {
        self.calls.push(format!("rebase {tip} onto {onto}"));
        Ok(self.rebase.take().expect("one rebase per run"))
    }
    fn commits(&mut self, base: &str, tip: &str) -> Result<Vec<String>, Failure> {
        Ok(vec![format!("{base}..{tip} commit")])
    }
    fn fast_forward_dev(&mut self, to: &str) -> Result<(), Failure> {
        self.calls.push(format!("fast_forward {to}"));
        self.refs.insert("dev".into(), to.into());
        Ok(())
    }
    fn push_dev(&mut self) -> Result<(), Failure> {
        self.calls.push("push".into());
        Ok(())
    }
}

struct FakeChecks {
    verify_passes: bool,
    build_passes: bool,
    calls: Vec<String>,
}

impl FakeChecks {
    fn passing() -> Self {
        Self {
            verify_passes: true,
            build_passes: true,
            calls: Vec::new(),
        }
    }
}

impl Checks for FakeChecks {
    fn verify(&mut self, tip: &str) -> Result<VerifyRun, Failure> {
        self.calls.push(format!("verify {tip}"));
        Ok(VerifyRun {
            passed: self.verify_passes,
            log: PathBuf::from("/logs/run.log"),
        })
    }
    fn build(&mut self) -> Result<bool, Failure> {
        self.calls.push("build".into());
        Ok(self.build_passes)
    }
}

fn request(mode: Mode) -> Request {
    Request {
        branch: "feature".into(),
        mode,
        verify: true,
    }
}

fn land(push: bool) -> Request {
    request(Mode::Land { push })
}

fn passed() -> Verification {
    Verification::Passed {
        log: PathBuf::from("/logs/run.log"),
    }
}

#[test]
fn lands_through_every_state_in_order() {
    let mut git = FakeGit::new();
    let mut checks = FakeChecks::passing();
    let request = land(true);
    let mut state = State::Start;
    let mut seen = Vec::new();
    while !matches!(state, State::Finished(_)) {
        state = step(state, &request, &mut git, &mut checks).unwrap();
        seen.push(match &state {
            State::Start => "start",
            State::Synced { .. } => "synced",
            State::Rebased { .. } => "rebased",
            State::Verified { .. } => "verified",
            State::FastForwarded { .. } => "fast-forwarded",
            State::Finished(_) => "finished",
        });
    }
    assert_eq!(
        seen,
        [
            "synced",
            "rebased",
            "verified",
            "fast-forwarded",
            "finished"
        ]
    );
    assert_eq!(
        state,
        State::Finished(Outcome::Landed {
            commits: vec!["d1..r2 commit".into()],
            dev: "r2".into(),
            verification: passed(),
            built: true,
            pushed: true,
        })
    );
    assert_eq!(
        git.calls,
        [
            "main_checkout",
            "fetch",
            "rebase f1 onto d1",
            "main_checkout",
            "fast_forward r2",
            "push"
        ]
    );
    assert_eq!(checks.calls, ["verify r2", "build"]);
}

#[test]
fn pushes_only_when_asked() {
    let mut git = FakeGit::new();
    let outcome = run(&land(false), &mut git, &mut FakeChecks::passing()).unwrap();
    assert!(matches!(outcome, Outcome::Landed { pushed: false, .. }));
    assert!(!git.calls.contains(&"push".to_owned()));
}

#[test]
fn refuses_a_dirty_main_checkout_before_touching_anything() {
    let mut git = FakeGit::new();
    git.changed = vec!["crates/steelgum/src/lib.rs".into()];
    let outcome = run(&land(true), &mut git, &mut FakeChecks::passing()).unwrap();
    let Outcome::Refused(reason) = outcome else {
        panic!("expected a refusal")
    };
    assert!(reason.contains("uncommitted changes"));
    assert!(reason.contains("crates/steelgum/src/lib.rs"));
    assert_eq!(git.calls, ["main_checkout"]);
}

#[test]
fn refuses_when_the_main_checkout_is_on_another_branch() {
    let mut git = FakeGit::new();
    git.branch = Some("feature".into());
    let outcome = run(&land(false), &mut git, &mut FakeChecks::passing()).unwrap();
    assert!(matches!(outcome, Outcome::Refused(reason) if reason.contains("check out dev")));
}

#[test]
fn check_mode_ignores_the_main_checkout_and_never_moves_dev() {
    let mut git = FakeGit::new();
    git.changed = vec!["someone-elses-work.rs".into()];
    let mut checks = FakeChecks::passing();
    let outcome = run(&request(Mode::Check), &mut git, &mut checks).unwrap();
    assert_eq!(
        outcome,
        Outcome::Checked {
            commits: vec!["d1..r2 commit".into()],
            tip: "r2".into(),
            verification: passed(),
        }
    );
    assert!(
        git.calls
            .iter()
            .all(|call| !call.starts_with("fast_forward"))
    );
    assert_eq!(checks.calls, ["verify r2"]);
}

#[test]
fn a_branch_already_on_dev_has_nothing_to_land() {
    let mut git = FakeGit::new().ancestor("f1", "d1");
    let outcome = run(&land(true), &mut git, &mut FakeChecks::passing()).unwrap();
    assert_eq!(outcome, Outcome::NothingToLand { dev: "d1".into() });
    assert!(outcome.succeeded());
}

#[test]
fn a_rebase_that_empties_the_branch_has_nothing_to_land() {
    let mut git = FakeGit::new();
    git.rebase = Some(Rebase::Clean { tip: "d1".into() });
    let outcome = run(&land(true), &mut git, &mut FakeChecks::passing()).unwrap();
    assert_eq!(outcome, Outcome::NothingToLand { dev: "d1".into() });
}

#[test]
fn a_conflict_stops_before_verification() {
    let report = ConflictReport {
        commit: "f1 feat: doors".into(),
        files: vec![ConflictFile {
            path: "a.rs".into(),
            kind: ConflictKind::BothChanged,
        }],
    };
    let mut git = FakeGit::new();
    git.rebase = Some(Rebase::Conflict(report.clone()));
    let mut checks = FakeChecks::passing();
    let outcome = run(&land(true), &mut git, &mut checks).unwrap();
    assert_eq!(outcome, Outcome::Conflict(report));
    assert!(checks.calls.is_empty());
}

#[test]
fn failed_verification_keeps_dev_and_names_the_log() {
    let mut git = FakeGit::new();
    let mut checks = FakeChecks {
        verify_passes: false,
        ..FakeChecks::passing()
    };
    let outcome = run(&land(true), &mut git, &mut checks).unwrap();
    assert_eq!(
        outcome,
        Outcome::VerifyFailed {
            commits: vec!["d1..r2 commit".into()],
            log: PathBuf::from("/logs/run.log"),
        }
    );
    assert_eq!(git.refs["dev"], "d1");
}

#[test]
fn skip_verify_goes_straight_to_the_fast_forward() {
    let mut git = FakeGit::new();
    let mut checks = FakeChecks::passing();
    let request = Request {
        verify: false,
        ..land(false)
    };
    let outcome = run(&request, &mut git, &mut checks).unwrap();
    assert!(matches!(
        outcome,
        Outcome::Landed {
            verification: Verification::Skipped,
            ..
        }
    ));
    assert_eq!(checks.calls, ["build"]);
}

#[test]
fn dev_moving_during_verification_refuses_the_fast_forward() {
    let mut git = FakeGit::new();
    let mut checks = FakeChecks::passing();
    let request = land(true);
    let mut state = step(State::Start, &request, &mut git, &mut checks).unwrap();
    state = step(state, &request, &mut git, &mut checks).unwrap();
    git.moved_dev = Some("d2".into());
    state = step(state, &request, &mut git, &mut checks).unwrap();
    state = step(state, &request, &mut git, &mut checks).unwrap();
    let State::Finished(Outcome::Refused(reason)) = state else {
        panic!("expected a refusal")
    };
    assert!(reason.contains("dev moved"));
    assert_eq!(git.refs["dev"], "d2");
}

#[test]
fn a_failed_build_reports_failure_and_does_not_push() {
    let mut git = FakeGit::new();
    let mut checks = FakeChecks {
        build_passes: false,
        ..FakeChecks::passing()
    };
    let outcome = run(&land(true), &mut git, &mut checks).unwrap();
    assert!(matches!(
        outcome,
        Outcome::Landed {
            built: false,
            pushed: false,
            ..
        }
    ));
    assert!(!outcome.succeeded());
    assert!(!git.calls.contains(&"push".to_owned()));
}

#[test]
fn catches_up_with_origin_before_rebasing() {
    let mut git = FakeGit::new().ancestor("d1", "o1");
    git.remote_dev = Some("o1".into());
    let outcome = run(&land(false), &mut git, &mut FakeChecks::passing()).unwrap();
    assert!(matches!(outcome, Outcome::Landed { .. }));
    assert!(git.calls.contains(&"fast_forward o1".to_owned()));
    assert!(git.calls.contains(&"rebase f1 onto o1".to_owned()));
}

#[test]
fn refuses_when_dev_and_origin_diverged() {
    let mut git = FakeGit::new();
    git.remote_dev = Some("o1".into());
    let outcome = run(&land(true), &mut git, &mut FakeChecks::passing()).unwrap();
    assert!(matches!(outcome, Outcome::Refused(reason) if reason.contains("diverged")));
    assert!(git.calls.iter().all(|call| !call.starts_with("rebase")));
}

#[test]
fn refuses_an_unknown_branch() {
    let mut git = FakeGit::new();
    let request = Request {
        branch: "missing".into(),
        ..land(false)
    };
    let outcome = run(&request, &mut git, &mut FakeChecks::passing()).unwrap();
    assert!(matches!(outcome, Outcome::Refused(reason) if reason.contains("missing")));
}

//! Sessions against temporary repositories with a fake `scripts/verify.py`.

use std::process::Command;

use super::*;
use crate::land::flow::{self, Outcome, Request};
use crate::land::repository::{Repository, Verifier};

/// Every process runs except the listed ones.
struct Ended(Vec<u32>);

impl Processes for Ended {
    fn running(&self, claim: &Claim) -> Result<bool, Failure> {
        Ok(!self.0.contains(&claim.pid))
    }
}

/// A repository with `dev` and a `feature` branch one commit ahead, whose
/// `scripts/verify.py` leaves a Cargo target folder and passes or fails.
struct TempRepo {
    root: PathBuf,
    main: PathBuf,
}

const FAKE_VERIFY: &str = r#"import os, sys
os.makedirs("target", exist_ok=True)
open("target/CACHEDIR.TAG", "w").close()
log = sys.argv[sys.argv.index("--log") + 1]
os.makedirs(os.path.dirname(log), exist_ok=True)
open(log, "w").write("fake verify\n")
sys.exit(int(os.environ.get("FAKE_VERIFY_EXIT", EXIT)))
"#;

impl TempRepo {
    fn new(name: &str, verify_exit: u8) -> Self {
        let root = std::env::temp_dir().join(format!(
            "steelgum-land-session-{name}-{}",
            std::process::id()
        ));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let main = root.join("repo");
        fs::create_dir_all(main.join("scripts")).unwrap();
        let repo = Self { root, main };
        repo.git(&["init", "--quiet", "--initial-branch=dev"]);
        fs::write(
            repo.main.join("scripts/verify.py"),
            FAKE_VERIFY.replace("EXIT", &verify_exit.to_string()),
        )
        .unwrap();
        fs::write(repo.main.join(".gitignore"), "target/\n").unwrap();
        repo.commit("base");
        repo.git(&["checkout", "--quiet", "-b", "feature"]);
        fs::write(repo.main.join("feature.txt"), "feature\n").unwrap();
        repo.commit("feature");
        repo.git(&["checkout", "--quiet", "dev"]);
        repo
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false"])
            .args(arguments)
            .current_dir(&self.main)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {arguments:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "-m", message]);
    }

    fn worktrees(&self) -> usize {
        self.git(&["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count()
    }

    fn open<'p>(
        &self,
        mode: Mode,
        wait: Wait,
        processes: &'p dyn Processes,
    ) -> Result<Session<'p>, Failure> {
        Session::open(&Opening {
            start: &self.main,
            branch: "feature",
            mode,
            wait,
            interrupted: &AtomicBool::new(false),
            processes,
        })
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn two_checks_at_once_use_their_own_worktrees_and_no_lock() {
    let repo = TempRepo::new("two-checks", 0);
    let processes = Ended(Vec::new());
    let first = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    let second = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    assert_ne!(first.worktree.path, second.worktree.path);
    assert_eq!(first.worktree.path.parent(), second.worktree.path.parent());
    first.add_worktree("feature").unwrap();
    second.add_worktree("feature").unwrap();
    assert_eq!(repo.worktrees(), 3);
    assert!(!repo.main.join(".git").join(LOCK_FILE).exists());

    let first_path = first.worktree.path.clone();
    drop(first);
    assert!(!first_path.exists());
    assert!(second.worktree.path.is_dir(), "the other check carries on");
    drop(second);
    assert_eq!(repo.worktrees(), 1);
}

#[test]
fn a_failed_check_removes_its_worktree_and_keeps_its_build_cache() {
    let repo = TempRepo::new("failed-check", 1);
    let processes = Ended(Vec::new());
    let session = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    let worktree = session.worktree.clone();
    let request = Request {
        branch: "feature".into(),
        mode: Mode::Check,
        verify: true,
    };
    let outcome = flow::run(
        &request,
        &mut Repository { session: &session },
        &mut Verifier {
            session: &session,
            branch: "feature".into(),
        },
    )
    .unwrap();
    assert!(
        matches!(outcome, Outcome::VerifyFailed { .. }),
        "{outcome:?}"
    );
    assert!(worktree.path.join("target").is_dir());
    drop(session);
    assert!(!worktree.path.exists());
    assert_eq!(repo.worktrees(), 1);
    assert!(worktree.cache.join("target/CACHEDIR.TAG").is_file());
}

#[test]
fn a_check_removes_worktrees_whose_process_has_ended() {
    let repo = TempRepo::new("abandoned", 0);
    let checks = repo.root.join("repo-checks");
    let abandoned = checks.join("feature-4000000-0");
    let path = abandoned.to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "--quiet", "--detach", &path, "feature"]);
    let running = checks.join("feature-4000001-0");
    let path = running.to_string_lossy().into_owned();
    repo.git(&["worktree", "add", "--quiet", "--detach", &path, "feature"]);

    let processes = Ended(vec![4_000_000]);
    let session = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    assert!(!abandoned.exists());
    assert!(running.is_dir(), "a running check keeps its worktree");
    drop(session);
    assert_eq!(repo.worktrees(), 2);
}

#[test]
fn a_landing_holds_the_lock_until_it_ends() {
    let repo = TempRepo::new("landing", 0);
    let processes = Ended(Vec::new());
    let lock = repo.main.join(".git").join(LOCK_FILE);
    let landing = repo
        .open(Mode::Land { push: false }, Wait::FailFast, &processes)
        .unwrap();
    let text = fs::read_to_string(&lock).unwrap();
    let claim = Claim::parse(&text).unwrap();
    assert_eq!(
        (claim.pid, claim.branch.as_str()),
        (std::process::id(), "feature")
    );

    let Err(problem) = repo.open(Mode::Land { push: false }, Wait::FailFast, &processes) else {
        panic!("a second landing took a held lock");
    };
    assert!(problem.to_string().contains("held by pid"), "{problem}");
    let check = repo.open(Mode::Check, Wait::Queue, &processes);
    assert!(check.is_ok(), "a check never waits for a landing");
    drop(check);

    drop(landing);
    assert!(!lock.exists());
    let again = repo.open(Mode::Land { push: false }, Wait::FailFast, &processes);
    assert!(again.is_ok());
}

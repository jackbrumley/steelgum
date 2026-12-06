//! Sessions against temporary repositories: a Steelgum stand-in with a fake
//! `scripts/verify.py` and `scripts/game_audit.py`, and a paired game beside it.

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

static NOT_INTERRUPTED: AtomicBool = AtomicBool::new(false);
static INTERRUPTED: AtomicBool = AtomicBool::new(true);

const GAME: PairedGame = PairedGame {
    folder: "game",
    branch: "main",
    clone_url: "https://example.com/game.git",
};

/// The fake verify leaves a Cargo target folder, writes its arguments to
/// its log and passes or fails.
const FAKE_VERIFY: &str = r#"import os, sys
os.makedirs("target", exist_ok=True)
open("target/CACHEDIR.TAG", "w").close()
log = sys.argv[sys.argv.index("--log") + 1]
os.makedirs(os.path.dirname(log), exist_ok=True)
open(log, "w").write("\n".join(sys.argv[1:]))
sys.exit(EXIT)
"#;

/// The fake game audit passes every game. A branch that needs a stricter
/// audit commits [`STRICT_AUDIT`] over it.
const FAKE_AUDIT: &str = r#"import json
print(json.dumps({"summary": "Game code: 1 lines · ledger OK", "ledger": {"ok": True, "errors": []}}))
"#;

/// Fails a game that holds `over-ledger.txt`, as a real audit fails a game
/// whose ledger the new rules no longer match.
const STRICT_AUDIT: &str = r#"import json, os, sys
over = os.path.exists(os.path.join(sys.argv[1], "over-ledger.txt"))
errors = ["The ledger was measured with audit rules version 1"] if over else []
print(json.dumps({"summary": "Game code: 1 lines", "ledger": {"ok": not over, "errors": errors}}))
sys.exit(1 if over else 0)
"#;

/// `ROOT/repo`, with `dev` and a `feature` branch one commit ahead, and
/// `ROOT/game` with a `main` branch.
struct TempRepo {
    root: PathBuf,
    main: PathBuf,
    game: PathBuf,
}

fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn commit(directory: &Path, message: &str) {
    git(directory, &["add", "--all"]);
    git(directory, &["commit", "--quiet", "-m", message]);
}

fn worktrees(directory: &Path) -> usize {
    git(directory, &["worktree", "list", "--porcelain"])
        .lines()
        .filter(|line| line.starts_with("worktree "))
        .count()
}

impl TempRepo {
    fn new(name: &str, verify_exit: u8) -> Self {
        let root = std::env::temp_dir().join(format!(
            "steelgum-land-session-{name}-{}",
            std::process::id()
        ));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let repo = Self {
            main: root.join("repo"),
            game: root.join("game"),
            root,
        };
        fs::create_dir_all(repo.main.join("scripts")).unwrap();
        git(&repo.main, &["init", "--quiet", "--initial-branch=dev"]);
        fs::write(
            repo.main.join("scripts/verify.py"),
            FAKE_VERIFY.replace("EXIT", &verify_exit.to_string()),
        )
        .unwrap();
        fs::write(repo.main.join("scripts/game_audit.py"), FAKE_AUDIT).unwrap();
        fs::write(repo.main.join(".gitignore"), "target/\n").unwrap();
        commit(&repo.main, "base");
        git(&repo.main, &["checkout", "--quiet", "-b", "feature"]);
        fs::write(repo.main.join("feature.txt"), "feature\n").unwrap();
        commit(&repo.main, "feature");
        git(&repo.main, &["checkout", "--quiet", "dev"]);

        fs::create_dir_all(&repo.game).unwrap();
        git(&repo.game, &["init", "--quiet", "--initial-branch=main"]);
        fs::write(repo.game.join("game.txt"), "game\n").unwrap();
        commit(&repo.game, "game");
        repo
    }

    fn open<'p>(
        &self,
        mode: Mode,
        wait: Wait,
        processes: &'p dyn Processes,
    ) -> Result<Session<'p>, Failure> {
        self.open_with(mode, wait, processes, &NOT_INTERRUPTED, &[])
    }

    fn open_with<'p>(
        &self,
        mode: Mode,
        wait: Wait,
        processes: &'p dyn Processes,
        interrupted: &'p AtomicBool,
        game_branches: &[GameBranch],
    ) -> Result<Session<'p>, Failure> {
        Session::open(&Opening {
            start: &self.main,
            branch: "feature",
            mode,
            wait,
            games: &[GAME],
            game_branches,
            interrupted,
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
fn a_workspace_puts_each_game_beside_the_candidate() {
    let repo = TempRepo::new("layout", 0);
    let processes = Ended(Vec::new());
    let session = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    session.add_worktree("feature").unwrap();
    let game = &session.workspace.game_paths()[0];
    assert_eq!(game.parent(), session.workspace.steelgum.path.parent());
    // The game's `../repo/...` path dependencies reach the candidate.
    assert!(game.join("../repo/feature.txt").is_file());
    assert!(game.join("game.txt").is_file());
    assert_eq!(worktrees(&repo.game), 2);
    drop(session);
    assert_eq!(worktrees(&repo.game), 1);
}

#[test]
fn a_missing_game_stops_before_anything_starts() {
    let repo = TempRepo::new("missing-game", 0);
    fs::remove_dir_all(&repo.game).unwrap();
    let processes = Ended(Vec::new());
    let Err(problem) = repo.open(Mode::Land { push: false }, Wait::Queue, &processes) else {
        panic!("a landing started without its paired game");
    };
    assert!(
        problem
            .to_string()
            .contains("git clone https://example.com/game.git"),
        "{problem}"
    );
    assert!(!repo.main.join(".git").join(LOCK_FILE).exists());
    fs::create_dir_all(&repo.game).unwrap();
}

#[test]
fn two_checks_at_once_use_their_own_workspaces_and_the_last_removes_the_folder() {
    let repo = TempRepo::new("two-checks", 0);
    let processes = Ended(Vec::new());
    let first = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    let second = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    assert_ne!(first.workspace.root, second.workspace.root);
    let checks = repo.root.join("repo-checks");
    assert_eq!(first.workspace.root.parent(), Some(checks.as_path()));
    first.add_worktree("feature").unwrap();
    second.add_worktree("feature").unwrap();
    assert_eq!(worktrees(&repo.main), 3);
    assert!(!repo.main.join(".git").join(LOCK_FILE).exists());

    let first_root = first.workspace.root.clone();
    drop(first);
    assert!(!first_root.exists());
    assert!(
        second.workspace.steelgum.path.is_dir(),
        "the other check carries on"
    );
    drop(second);
    assert_eq!(worktrees(&repo.main), 1);
    assert_eq!(worktrees(&repo.game), 1);
    assert!(!checks.exists(), "the last check removes the checks folder");
}

#[test]
fn a_failed_check_removes_its_workspace_and_passes_the_games_to_verify() {
    let repo = TempRepo::new("failed-check", 1);
    let processes = Ended(Vec::new());
    let session = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    let workspace = session.workspace.clone();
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
    let Outcome::VerifyFailed { log, .. } = outcome else {
        panic!("{outcome:?}");
    };
    let arguments = fs::read_to_string(log).unwrap();
    assert!(
        arguments.ends_with(&format!("--game\n{}", workspace.game_paths()[0].display())),
        "{arguments}"
    );
    assert!(workspace.steelgum.path.join("target").is_dir());
    drop(session);
    assert!(!workspace.root.exists());
    assert_eq!(worktrees(&repo.main), 1);
    assert!(
        workspace
            .steelgum
            .cache
            .join("target/CACHEDIR.TAG")
            .is_file()
    );
}

#[test]
fn a_check_removes_workspaces_whose_process_has_ended() {
    let repo = TempRepo::new("abandoned", 0);
    let checks = repo.root.join("repo-checks");
    let add = |folder: &str| {
        let root = checks.join(folder);
        let steelgum = root.join("repo").to_string_lossy().into_owned();
        git(
            &repo.main,
            &[
                "worktree", "add", "--quiet", "--detach", &steelgum, "feature",
            ],
        );
        let game = root.join("game").to_string_lossy().into_owned();
        git(
            &repo.game,
            &["worktree", "add", "--quiet", "--detach", &game, "main"],
        );
        root
    };
    let abandoned = add("feature-4000000-0");
    let running = add("feature-4000001-0");

    let processes = Ended(vec![4_000_000]);
    let session = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    assert!(!abandoned.exists());
    assert!(running.is_dir(), "a running check keeps its workspace");
    drop(session);
    assert_eq!(worktrees(&repo.main), 2);
    assert_eq!(worktrees(&repo.game), 2);
}

#[test]
fn a_landing_holds_the_lock_until_it_ends() {
    let repo = TempRepo::new("landing", 0);
    let processes = Ended(Vec::new());
    let lock = repo.main.join(".git").join(LOCK_FILE);
    let landing = repo
        .open(Mode::Land { push: false }, Wait::FailFast, &processes)
        .unwrap();
    assert_eq!(landing.workspace.root, repo.root.join("repo-landing"));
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

#[test]
fn fetches_take_turns() {
    let repo = TempRepo::new("fetch", 0);
    let processes = Ended(Vec::new());
    let first = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    let second = repo
        .open_with(Mode::Check, Wait::Queue, &processes, &INTERRUPTED, &[])
        .unwrap();
    let fetching = first.fetch_lock().unwrap();
    let Err(problem) = second.fetch_lock() else {
        panic!("two fetches ran at once");
    };
    assert!(
        problem.to_string().contains("waiting for the fetch lock"),
        "{problem}"
    );
    drop(fetching);
    assert!(!repo.main.join(".git").join(FETCH_LOCK_FILE).exists());
    let third = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    assert!(third.fetch_lock().is_ok());
}

fn upgrade() -> GameBranch {
    GameBranch::parse("game=upgrade").unwrap()
}

#[test]
fn with_game_verifies_against_the_named_game_branch() {
    let repo = TempRepo::new("with-game", 0);
    git(&repo.game, &["checkout", "--quiet", "-b", "upgrade"]);
    fs::write(repo.game.join("upgrade.txt"), "upgrade\n").unwrap();
    commit(&repo.game, "upgrade");
    git(&repo.game, &["checkout", "--quiet", "main"]);
    let processes = Ended(Vec::new());
    let session = repo
        .open_with(
            Mode::Check,
            Wait::Queue,
            &processes,
            &NOT_INTERRUPTED,
            &[upgrade()],
        )
        .unwrap();
    session.add_worktree("feature").unwrap();
    let game = &session.workspace.games[0];
    assert_eq!(game.checkout.branch, "upgrade");
    assert!(game.checkout.advances());
    assert!(game.worktree.path.join("upgrade.txt").is_file());
    drop(session);
    let plain = repo.open(Mode::Check, Wait::Queue, &processes).unwrap();
    assert!(
        !plain.workspace.games[0].checkout.advances(),
        "without --with-game, main"
    );
}

#[test]
fn a_game_branch_that_does_not_fast_forward_is_refused_before_the_lock() {
    let repo = TempRepo::new("with-game-diverged", 0);
    git(&repo.game, &["checkout", "--quiet", "-b", "upgrade"]);
    fs::write(repo.game.join("upgrade.txt"), "upgrade\n").unwrap();
    commit(&repo.game, "upgrade");
    git(&repo.game, &["checkout", "--quiet", "main"]);
    fs::write(repo.game.join("main.txt"), "main moved\n").unwrap();
    commit(&repo.game, "main moved on");
    let processes = Ended(Vec::new());
    let Err(problem) = repo.open_with(
        Mode::Land { push: false },
        Wait::Queue,
        &processes,
        &NOT_INTERRUPTED,
        &[upgrade()],
    ) else {
        panic!("a diverged game branch was accepted");
    };
    let problem = problem.to_string();
    assert!(
        problem.contains("does not fast-forward from game main"),
        "{problem}"
    );
    assert!(problem.contains("rebase main upgrade"), "{problem}");
    assert!(!repo.main.join(".git").join(LOCK_FILE).exists());
    assert!(!repo.main.join(".git").join(QUEUE_FOLDER).exists());
}

fn check_outcome(repo: &TempRepo, game_branches: &[GameBranch]) -> Outcome {
    let processes = Ended(Vec::new());
    let session = repo
        .open_with(
            Mode::Check,
            Wait::Queue,
            &processes,
            &NOT_INTERRUPTED,
            game_branches,
        )
        .unwrap();
    let request = Request {
        branch: "feature".into(),
        mode: Mode::Check,
        verify: true,
    };
    flow::run(
        &request,
        &mut Repository { session: &session },
        &mut Verifier {
            session: &session,
            branch: "feature".into(),
        },
    )
    .unwrap()
}

#[test]
fn the_candidates_game_audit_refuses_a_game_until_a_game_branch_fixes_it() {
    let repo = TempRepo::new("audit", 0);
    // The game passes dev's audit; the candidate brings a stricter one.
    fs::write(repo.game.join("over-ledger.txt"), "over\n").unwrap();
    commit(&repo.game, "over the new ledger");
    git(&repo.main, &["checkout", "--quiet", "feature"]);
    fs::write(repo.main.join("scripts/game_audit.py"), STRICT_AUDIT).unwrap();
    commit(&repo.main, "stricter audit");
    git(&repo.main, &["checkout", "--quiet", "dev"]);

    let Outcome::AuditFailed { audits, .. } = check_outcome(&repo, &[]) else {
        panic!("the candidate's audit did not refuse the game");
    };
    let text = audits[0].describe();
    assert!(text.contains("Game audit game main: FAILED"), "{text}");
    assert!(text.contains("audit rules version 1"), "{text}");
    assert!(text.contains("--with-game game=GAME_BRANCH"), "{text}");

    git(&repo.game, &["checkout", "--quiet", "-b", "upgrade"]);
    fs::remove_file(repo.game.join("over-ledger.txt")).unwrap();
    commit(&repo.game, "rebaseline");
    git(&repo.game, &["checkout", "--quiet", "main"]);
    let outcome = check_outcome(&repo, &[upgrade()]);
    let Outcome::Checked { audits, .. } = &outcome else {
        panic!("{outcome:?}");
    };
    assert!(!audits[0].failed(), "{audits:?}");
    assert_eq!(audits[0].branch, "upgrade");
}

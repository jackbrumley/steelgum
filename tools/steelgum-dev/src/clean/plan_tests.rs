//! `cargo dev clean` against temporary repositories.

use std::collections::HashMap;
use std::fs;
use std::process::Command;

use super::*;
use crate::clean::after_landing;
use crate::clean::targets::CARGO_CACHE_TAG;
use crate::land::claim::{self, Claim};

/// Every process runs except the listed ones.
struct Ended(Vec<u32>);

impl Processes for Ended {
    fn running(&self, claim: &Claim) -> Result<bool, Failure> {
        Ok(!self.0.contains(&claim.pid))
    }
}

const TARGET_BYTES: usize = 64 * 1024;

fn git(directory: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Give `root` a target folder holding `TARGET_BYTES`.
fn add_target(root: &Path) -> PathBuf {
    let target = root.join("target");
    fs::create_dir_all(target.join("debug")).unwrap();
    fs::write(target.join(CARGO_CACHE_TAG), "").unwrap();
    fs::write(target.join("debug/artifact"), vec![7_u8; TARGET_BYTES]).unwrap();
    target
}

/// `ROOT/repo` on `dev` and one worktree per state under `ROOT/trees`.
struct TempRepo {
    root: PathBuf,
    main: PathBuf,
}

impl TempRepo {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("steelgum-clean-{name}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let main = root.join("repo");
        fs::create_dir_all(&main).unwrap();
        let repo = Self { root, main };
        git(&repo.main, &["init", "--quiet", "--initial-branch=dev"]);
        fs::write(repo.main.join(".gitignore"), "target/\n").unwrap();
        repo.commit_in(&repo.main.clone(), "base.txt");
        repo
    }

    fn commit_in(&self, directory: &Path, file: &str) -> String {
        fs::write(directory.join(file), file).unwrap();
        git(directory, &["add", "--all"]);
        git(directory, &["commit", "--quiet", "-m", file]);
        git(directory, &["rev-parse", "HEAD"])
    }

    fn worktree(&self, branch: &str) -> PathBuf {
        let path = self.root.join("trees").join(branch);
        let text = path.to_string_lossy().into_owned();
        git(
            &self.main,
            &["worktree", "add", "--quiet", "-b", branch, &text, "dev"],
        );
        add_target(&path);
        path
    }

    /// A branch with one commit that `dev` then cherry-picks.
    fn landed(&self, branch: &str) -> PathBuf {
        let path = self.worktree(branch);
        let commit = self.commit_in(&path, &format!("{branch}.txt"));
        git(&self.main, &["cherry-pick", &commit]);
        path
    }

    /// One worktree in each state, by name.
    fn every_state(&self) -> HashMap<&'static str, PathBuf> {
        let mut trees = HashMap::new();
        trees.insert("landed", self.landed("landed"));
        let dirty = self.landed("dirty");
        fs::write(dirty.join("dirty.txt"), "edited").unwrap();
        trees.insert("dirty", dirty);
        let locked = self.landed("locked");
        let text = locked.to_string_lossy().into_owned();
        git(
            &self.main,
            &["worktree", "lock", "--reason", "agent at work", &text],
        );
        trees.insert("locked", locked);
        let active = self.worktree("active");
        self.commit_in(&active, "active.txt");
        trees.insert("active", active);
        trees.insert("fresh", self.worktree("fresh"));
        // Landed by fast-forwarding dev to it, as `cargo dev land` does for a
        // branch already on dev's tip.
        let forwarded = self.worktree("forwarded");
        self.commit_in(&forwarded, "forwarded.txt");
        git(&self.main, &["merge", "--quiet", "--ff-only", "forwarded"]);
        trees.insert("forwarded", forwarded);
        let detached = self.root.join("trees/detached");
        let text = detached.to_string_lossy().into_owned();
        git(
            &self.main,
            &["worktree", "add", "--quiet", "--detach", &text, "dev"],
        );
        add_target(&detached);
        trees.insert("detached", detached);
        trees
    }

    fn clean(&self, apply: bool, budget_bytes: u64) -> Vec<Line> {
        clean(
            &self.main,
            Options {
                apply,
                budget_bytes,
            },
            &Ended(Vec::new()),
        )
        .unwrap()
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let locked = text(&self.root.join("trees/locked"));
        // A locked worktree must be unlocked before its folder goes.
        let _unlocked = Command::new("git")
            .args(["worktree", "unlock", &locked])
            .current_dir(&self.main)
            .output();
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn line_for<'a>(lines: &'a [Line], path: &Path) -> &'a Line {
    lines
        .iter()
        .find(|line| line.path == path)
        .unwrap_or_else(|| panic!("no line for {}: {lines:#?}", path.display()))
}

#[test]
fn classifies_landed_active_dirty_locked_and_detached_worktrees() {
    let repo = TempRepo::new("classify");
    let trees = repo.every_state();
    let lines = repo.clean(false, DEFAULT_BUDGET_BYTES);
    let expected = [
        ("landed", "landed"),
        ("forwarded", "landed"),
        ("dirty", "dirty"),
        ("locked", "locked"),
        ("active", "active"),
        ("fresh", "active"),
        ("detached", "detached"),
    ];
    for (tree, state) in expected {
        assert_eq!(line_for(&lines, &trees[tree]).kind, state, "{tree}");
    }
    assert_eq!(line_for(&lines, &repo.main).kind, "main");
    let fresh = line_for(&lines, &trees["fresh"]);
    assert!(matches!(&fresh.action, Action::Keep(reason) if reason.contains("just started")));
    let locked = line_for(&lines, &trees["locked"]);
    assert!(matches!(&locked.action, Action::Keep(reason) if reason.contains("agent at work")));
}

#[test]
fn a_dry_run_removes_nothing() {
    let repo = TempRepo::new("dry-run");
    let trees = repo.every_state();
    let lines = repo.clean(false, 1);
    for path in trees.values() {
        assert!(
            path.join("target/debug/artifact").is_file(),
            "{}",
            path.display()
        );
    }
    let landed = line_for(&lines, &trees["landed"]);
    assert!(matches!(landed.action, Action::Remove(_)), "{landed:?}");
    assert!(landed.bytes >= TARGET_BYTES as u64);
    assert!(
        lines
            .iter()
            .all(|line| !matches!(line.action, Action::Removed(_)))
    );
}

#[test]
fn apply_removes_only_landed_clean_unlocked_worktrees() {
    let repo = TempRepo::new("apply");
    let trees = repo.every_state();
    let lines = repo.clean(true, DEFAULT_BUDGET_BYTES);
    for removed in ["landed", "forwarded"] {
        assert!(!trees[removed].exists(), "{removed}");
        assert!(matches!(
            line_for(&lines, &trees[removed]).action,
            Action::Removed(_)
        ));
    }
    for kept in ["dirty", "locked", "active", "fresh", "detached"] {
        assert!(trees[kept].join("target").is_dir(), "{kept}");
    }
    let dirty = line_for(&lines, &trees["dirty"]);
    assert!(matches!(&dirty.action, Action::Keep(reason) if reason.contains("uncommitted")));
    let branches = git(&repo.main, &["worktree", "list"]);
    assert!(!branches.contains("[landed]"), "{branches}");
}

#[test]
fn the_budget_wipes_only_an_oversized_target() {
    let repo = TempRepo::new("budget");
    let big = add_target(&repo.main);
    let small_root = repo.main.join("apps/small");
    fs::create_dir_all(&small_root).unwrap();
    let small = small_root.join("target");
    fs::create_dir_all(&small).unwrap();
    fs::write(small.join(CARGO_CACHE_TAG), "").unwrap();
    let budget = (TARGET_BYTES / 2) as u64;

    let dry = repo.clean(false, budget);
    assert!(matches!(line_for(&dry, &big).action, Action::Remove(_)));
    assert!(big.is_dir());
    let applied = repo.clean(true, budget);
    let wiped = line_for(&applied, &big);
    assert!(matches!(wiped.action, Action::Removed(_)), "{wiped:?}");
    assert!(wiped.bytes > budget);
    assert!(!big.exists());
    assert!(small.is_dir(), "a target under the budget stays");
}

#[test]
fn after_landing_removes_the_landed_worktree_and_keeps_a_dirty_one() {
    let repo = TempRepo::new("after-landing");
    let landed = repo.landed("agent-work");
    let lines = after_landing(&repo.main, "agent-work").unwrap();
    assert!(!landed.exists());
    assert!(matches!(lines[0].action, Action::Removed(_)), "{lines:?}");

    let dirty = repo.landed("agent-dirty");
    fs::write(dirty.join("notes.txt"), "not committed").unwrap();
    let lines = after_landing(&repo.main, "agent-dirty").unwrap();
    assert!(dirty.join("target").is_dir());
    let Action::Keep(reason) = &lines[0].action else {
        panic!("{lines:?}");
    };
    assert!(reason.contains("uncommitted"), "{reason}");
}

#[test]
fn stale_checks_go_and_a_held_landing_lock_keeps_the_landing_workspace() {
    let repo = TempRepo::new("workspaces");
    let checks = repo.root.join("repo-checks");
    let add = |folder: &str| {
        let path = checks.join(folder).join("repo");
        let text = path.to_string_lossy().into_owned();
        git(
            &repo.main,
            &["worktree", "add", "--quiet", "--detach", &text, "dev"],
        );
        add_target(&path);
        checks.join(folder)
    };
    let ended = add("feature-4000000-0");
    let running = add("feature-4000001-0");
    let landing = repo.root.join("repo-landing/repo");
    let text = landing.to_string_lossy().into_owned();
    git(
        &repo.main,
        &["worktree", "add", "--quiet", "--detach", &text, "dev"],
    );
    let lock = repo.main.join(".git/steelgum-land.lock");
    let holder = Claim {
        pid: 4_000_002,
        process_start: None,
        branch: "landing-now".into(),
        started: "2026-12-06T10:00:00.000Z".into(),
    };
    assert!(claim::create(&lock, &holder).unwrap());

    let processes = Ended(vec![4_000_000]);
    let options = Options {
        apply: true,
        budget_bytes: DEFAULT_BUDGET_BYTES,
    };
    let lines = clean(&repo.main, options, &processes).unwrap();
    assert!(!ended.exists());
    assert!(matches!(
        line_for(&lines, &ended).action,
        Action::Removed(_)
    ));
    assert!(running.is_dir());
    assert!(landing.is_dir(), "a landing holds the lock");
    let kept = line_for(&lines, &repo.root.join("repo-landing"));
    assert!(matches!(&kept.action, Action::Keep(reason) if reason.contains("landing-now")));
    assert!(
        lock.is_file(),
        "clean never takes over a running landing's lock"
    );
}

/// A process working in `folder` until it is ended.
#[cfg(target_os = "linux")]
fn work_in(folder: &Path) -> crate::clean::in_use::tests::Running {
    crate::clean::in_use::tests::Running(
        Command::new("sleep")
            .arg("600")
            .current_dir(folder)
            .spawn()
            .unwrap(),
    )
}

#[cfg(target_os = "linux")]
#[test]
fn a_worktree_or_target_a_process_uses_is_kept_until_it_ends() {
    let repo = TempRepo::new("in-use");
    let landed = repo.landed("agent-running");
    let child = work_in(&landed);
    let using = format!("in use by pid {} (sleep, works in here)", child.0.id());
    for lines in [
        repo.clean(false, DEFAULT_BUDGET_BYTES),
        repo.clean(true, DEFAULT_BUDGET_BYTES),
        after_landing(&repo.main, "agent-running").unwrap(),
    ] {
        let kept = line_for(&lines, &landed);
        assert_eq!(kept.action, Action::Keep(using.clone()), "{kept:?}");
    }
    assert!(landed.join("target/debug/artifact").is_file());
    child.end();
    let lines = after_landing(&repo.main, "agent-running").unwrap();
    assert!(matches!(
        line_for(&lines, &landed).action,
        Action::Removed(_)
    ));
    assert!(!landed.exists());

    let big = add_target(&repo.main);
    let budget = (TARGET_BYTES / 2) as u64;
    let child = work_in(&big.join("debug"));
    let using = format!("in use by pid {} (sleep, works in here)", child.0.id());
    let kept = repo.clean(true, budget);
    assert_eq!(line_for(&kept, &big).action, Action::Keep(using));
    assert!(big.join("debug/artifact").is_file());
    child.end();
    let wiped = repo.clean(true, budget);
    assert!(matches!(line_for(&wiped, &big).action, Action::Removed(_)));
    assert!(!big.exists());
}

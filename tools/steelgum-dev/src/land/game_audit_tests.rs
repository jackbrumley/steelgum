use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::land::games::PairedGame;

/// A folder for one test, removed when it drops.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("steelgum-game-audit-{name}-{}", std::process::id()));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// This checkout: the candidate whose audit script and rules the tests run.
fn steelgum() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn checkout(branch: &str) -> GameCheckout {
    GameCheckout {
        game: PairedGame {
            folder: "fixture-game",
            branch: "main",
            clone_url: "https://example.com/fixture-game.git",
        },
        main: PathBuf::from("/games/fixture-game"),
        branch: branch.into(),
        commit: "0123456789abcdef".into(),
    }
}

/// A one-file game with a ledger the candidate's audit wrote for it.
fn fixture_game(name: &str) -> Folder {
    let game = Folder::new(name);
    fs::create_dir_all(game.0.join("src")).unwrap();
    fs::write(
        game.0.join("Cargo.toml"),
        "[package]\nname = \"fixture-game\"\n",
    )
    .unwrap();
    fs::write(
        game.0.join("src/lib.rs"),
        "pub fn answer() -> u32 {\n    1\n}\n",
    )
    .unwrap();
    let written = Command::new(PYTHON)
        .arg(AUDIT_SCRIPT)
        .arg(&game.0)
        .arg("--init")
        .current_dir(steelgum())
        .output()
        .unwrap();
    assert!(written.status.success(), "{written:?}");
    game
}

fn problems(audit: &GameAudit) -> &[String] {
    match &audit.result {
        AuditResult::Failed { problems, .. } => problems,
        AuditResult::Passed { .. } => panic!("expected a failed audit: {audit:?}"),
    }
}

#[test]
fn a_game_within_its_ledger_passes() {
    let game = fixture_game("pass");
    let audit = audit(&steelgum(), &checkout("main"), &game.0).unwrap();
    assert!(!audit.failed(), "{audit:?}");
    assert!(
        audit.describe().contains("ledger OK"),
        "{}",
        audit.describe()
    );
}

#[test]
fn a_game_that_grows_past_its_ledger_fails() {
    let game = fixture_game("grown");
    fs::write(
        game.0.join("src/lib.rs"),
        "pub fn answer() -> u32 {\n    1\n}\n\npub fn more() -> u32 {\n    2\n}\n",
    )
    .unwrap();
    let audit = audit(&steelgum(), &checkout("main"), &game.0).unwrap();
    assert!(audit.failed(), "{audit:?}");
    assert!(!problems(&audit).is_empty());
}

#[test]
fn a_ledger_from_older_audit_rules_fails_with_the_fix() {
    let game = fixture_game("old-rules");
    let path = game.0.join("steelgum-game-ledger.json");
    let mut ledger: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let current = ledger["rules_version"].as_u64().unwrap();
    assert!(
        current > 1,
        "the audit rules have one version, so none is older"
    );
    ledger["rules_version"] = (current - 1).into();
    fs::write(&path, serde_json::to_string_pretty(&ledger).unwrap()).unwrap();

    let audit = audit(&steelgum(), &checkout("rules-fix"), &game.0).unwrap();
    assert!(
        problems(&audit)
            .iter()
            .any(|problem| problem.contains(&format!("audit rules version {}", current - 1))),
        "{audit:?}"
    );
    let text = audit.describe();
    for part in [
        "Game audit fixture-game rules-fix: FAILED",
        "fast-forwards from fixture-game main",
        "--rebaseline-rules-changed",
        "--with-game fixture-game=GAME_BRANCH",
    ] {
        assert!(text.contains(part), "{part:?} missing from:\n{text}");
    }
}

/// A candidate with its own audit script: land must run that one, not the
/// main checkout's.
fn candidate_with_script(name: &str, script: &str) -> Folder {
    let candidate = Folder::new(name);
    fs::create_dir_all(candidate.0.join("scripts")).unwrap();
    fs::write(candidate.0.join(AUDIT_SCRIPT), script).unwrap();
    candidate
}

#[test]
fn runs_the_candidates_own_audit_script() {
    let candidate = candidate_with_script(
        "own-script",
        "import json, sys\n\
         print(json.dumps({'summary': 'audited by ' + sys.argv[1], \
         'ledger': {'ok': True, 'errors': []}}))\n",
    );
    let game = Folder::new("own-script-game");
    let audit = audit(&candidate.0, &checkout("main"), &game.0).unwrap();
    assert_eq!(
        audit.result,
        AuditResult::Passed {
            summary: format!("audited by {}", game.0.display())
        }
    );
}

#[test]
fn an_audit_that_stops_without_a_report_fails_with_its_output() {
    let candidate = candidate_with_script(
        "stops",
        "import sys\nprint('Could not run the game audit: no porting plan', file=sys.stderr)\n\
         sys.exit(1)\n",
    );
    let game = Folder::new("stops-game");
    let audit = audit(&candidate.0, &checkout("main"), &game.0).unwrap();
    assert_eq!(
        problems(&audit),
        ["Could not run the game audit: no porting plan"]
    );
}

#[test]
fn a_verdict_that_disagrees_with_the_exit_status_is_an_error() {
    let candidate = candidate_with_script(
        "disagrees",
        "import json, sys\n\
         print(json.dumps({'summary': 's', 'ledger': {'ok': True, 'errors': []}}))\n\
         sys.exit(1)\n",
    );
    let game = Folder::new("disagrees-game");
    let problem = audit(&candidate.0, &checkout("main"), &game.0)
        .unwrap_err()
        .to_string();
    assert!(
        problem.contains("disagrees with its exit status"),
        "{problem}"
    );
}

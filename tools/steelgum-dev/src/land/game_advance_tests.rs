//! Moving a game's own branch, against temporary repositories.

use std::fs;
use std::process::Command;

use super::*;
use crate::land::games::PairedGame;

const GAME: PairedGame = PairedGame {
    folder: "game",
    branch: "main",
    clone_url: "https://example.com/game.git",
};

/// `ROOT/game` on `main`, with `upgrade` one commit ahead of it.
struct TempGame {
    root: PathBuf,
    main: PathBuf,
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
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl TempGame {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "steelgum-game-advance-{name}-{}",
            std::process::id()
        ));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let main = root.join("game");
        fs::create_dir_all(&main).unwrap();
        let game = Self { root, main };
        git(&game.main, &["init", "--quiet", "--initial-branch=main"]);
        game.commit("game.txt", "base");
        git(&game.main, &["checkout", "--quiet", "-b", "upgrade"]);
        game.commit("upgrade.txt", "upgrade");
        git(&game.main, &["checkout", "--quiet", "main"]);
        game
    }

    fn commit(&self, file: &str, message: &str) {
        fs::write(self.main.join(file), message).unwrap();
        git(&self.main, &["add", "--all"]);
        git(&self.main, &["commit", "--quiet", "-m", message]);
    }

    fn rev(&self, revision: &str) -> String {
        git(&self.main, &["rev-parse", revision])
    }

    fn checkout(&self) -> GameCheckout {
        GameCheckout {
            game: GAME,
            main: self.main.clone(),
            branch: "upgrade".into(),
            commit: self.rev("upgrade"),
        }
    }
}

impl Drop for TempGame {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

#[test]
fn a_checked_out_main_fast_forwards_to_the_verified_commit() {
    let game = TempGame::new("checked-out");
    let from = game.rev("main");
    let advance = advance(&game.checkout());
    assert_eq!(advance.state, Advance::Moved { from });
    assert_eq!(game.rev("main"), game.rev("upgrade"));
    assert!(
        game.main.join("upgrade.txt").is_file(),
        "the worktree moved too"
    );
    assert!(advance.describe().contains("not pushed"));
}

#[test]
fn a_main_checked_out_nowhere_moves_by_reference() {
    let game = TempGame::new("elsewhere");
    git(&game.main, &["checkout", "--quiet", "--detach", "main"]);
    let checkout = game.checkout();
    git(&game.main, &["branch", "--quiet", "-f", "upgrade", "main"]);
    // The verified commit is what moves, even though the branch has moved since.
    let advance = advance(&checkout);
    assert!(
        matches!(advance.state, Advance::Moved { .. }),
        "{advance:?}"
    );
    assert_eq!(game.rev("main"), checkout.commit);
}

#[test]
fn uncommitted_changes_stop_the_move_with_recovery_commands() {
    let game = TempGame::new("dirty");
    let before = game.rev("main");
    fs::write(game.main.join("game.txt"), "edited").unwrap();
    let checkout = game.checkout();
    let advance = advance(&checkout);
    let Advance::Failed { problem, recovery } = &advance.state else {
        panic!("{advance:?}");
    };
    assert!(problem.contains("uncommitted changes"), "{problem}");
    assert!(
        recovery.contains(&format!(
            "git -C {} merge --ff-only {}",
            game.main.display(),
            checkout.commit
        )),
        "{recovery:?}"
    );
    assert!(advance.describe().starts_with("GAME NOT UPDATED"));
    assert_eq!(game.rev("main"), before);
}

#[test]
fn a_main_that_moved_since_the_check_is_not_rewritten() {
    let game = TempGame::new("moved");
    let checkout = game.checkout();
    game.commit("other.txt", "someone else");
    let before = game.rev("main");
    let advance = advance(&checkout);
    assert!(advance.failed(), "{advance:?}");
    assert_eq!(game.rev("main"), before);
}

#[test]
fn pushing_updates_origin_and_reports_a_missing_remote() {
    let game = TempGame::new("push");
    let checkout = game.checkout();
    let moved = advance(&checkout);
    let unpushed = push(&checkout, moved.clone());
    let Advance::Failed { recovery, .. } = &unpushed.state else {
        panic!("{unpushed:?}");
    };
    assert_eq!(
        recovery,
        &[format!("git -C {} push origin main", game.main.display())]
    );

    let origin = game.root.join("origin.git");
    let origin_path = origin.to_string_lossy().into_owned();
    git(&game.root, &["init", "--quiet", "--bare", &origin_path]);
    git(&game.main, &["remote", "add", "origin", &origin_path]);
    let pushed = push(&checkout, moved);
    assert!(matches!(pushed.state, Advance::Pushed { .. }), "{pushed:?}");
    assert_eq!(git(&origin, &["rev-parse", "main"]), checkout.commit);
}

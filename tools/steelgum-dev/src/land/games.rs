//! The games every landing and check verifies against the candidate `dev`,
//! so an engine change that breaks a game is refused before it lands.
//!
//! The list is committed here, not kept per user, so every machine checks
//! the same games. Each game is a Git checkout beside Steelgum's main
//! checkout, named by its folder, and depends on Steelgum through
//! `../steelgum/crates/...` path dependencies. Land checks out the game's
//! `branch` next to the candidate worktree, in the same layout:
//!
//! ```text
//! ../steelgum-landing/steelgum        the rebased candidate
//! ../steelgum-landing/groundsector    the game's branch, detached
//! ```
//!
//! so the game's relative path dependencies resolve to the candidate, and
//! `cargo dev verify-game` runs from the candidate inside its verify slot.

use std::path::{Path, PathBuf};

use super::flow::Failure;
use super::session::git_output;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairedGame {
    /// The game's folder beside Steelgum's main checkout.
    pub folder: &'static str,
    /// The game branch that must keep building against `dev`.
    pub branch: &'static str,
    /// Where to clone the game from when its checkout is missing.
    pub clone_url: &'static str,
}

pub const PAIRED_GAMES: &[PairedGame] = &[PairedGame {
    folder: "groundsector",
    branch: "main",
    clone_url: "https://github.com/jackbrumley/groundsector.git",
}];

/// A paired game found on this machine: its main checkout and the commit
/// of its branch.
#[derive(Debug, Clone, PartialEq)]
pub struct GameCheckout {
    pub game: PairedGame,
    pub main: PathBuf,
    pub commit: String,
}

/// Find every game in `games` beside `steelgum_main`, or say how to get the
/// ones that are missing.
pub fn find(steelgum_main: &Path, games: &[PairedGame]) -> Result<Vec<GameCheckout>, Failure> {
    let parent = steelgum_main
        .parent()
        .ok_or_else(|| format!("{} has no parent folder", steelgum_main.display()))?;
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for game in games {
        let main = parent.join(game.folder);
        if !main.join(".git").exists() {
            missing.push(format!(
                "  {}: git clone {} {}",
                game.folder,
                game.clone_url,
                main.display()
            ));
            continue;
        }
        let revision = format!("{}^{{commit}}", game.branch);
        let commit = git_output(&main, &["rev-parse", "--verify", "--quiet", &revision])
            .map_err(|_| {
                format!(
                    "The paired game {} at {} has no branch {}. Fetch it: git -C {} fetch origin {}:{}",
                    game.folder,
                    main.display(),
                    game.branch,
                    main.display(),
                    game.branch,
                    game.branch
                )
            })?;
        found.push(GameCheckout {
            game: *game,
            main,
            commit,
        });
    }
    if !missing.is_empty() {
        return Err(format!(
            "Land verifies every paired game (tools/steelgum-dev/src/land/games.rs) against \
             the candidate dev, and these checkouts are missing. Clone them beside {}:\n{}",
            steelgum_main.display(),
            missing.join("\n")
        )
        .into());
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_game_names_the_clone_command() {
        let root = std::env::temp_dir().join(format!("steelgum-games-{}", std::process::id()));
        let steelgum = root.join("steelgum");
        std::fs::create_dir_all(&steelgum).unwrap();
        let game = PairedGame {
            folder: "some-game",
            branch: "main",
            clone_url: "https://example.com/some-game.git",
        };
        let problem = find(&steelgum, &[game]).unwrap_err().to_string();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(
            problem.contains(&format!(
                "some-game: git clone https://example.com/some-game.git {}",
                root.join("some-game").display()
            )),
            "{problem}"
        );
        assert!(find(&steelgum, &[]).unwrap().is_empty());
    }
}

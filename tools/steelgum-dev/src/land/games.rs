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

use steelgum_platform::error_chain::ErrorChain;

use super::flow::Failure;
use super::session::{git_output, is_ancestor};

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

/// `--with-game FOLDER=BRANCH`: verify the candidate against `branch`
/// instead of the game's own branch, and fast-forward the game's branch to
/// it once `dev` has moved. This lands an engine change together with the
/// game change it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameBranch {
    pub folder: String,
    pub branch: String,
}

impl GameBranch {
    pub fn parse(text: &str) -> Result<Self, String> {
        match text.split_once('=') {
            Some((folder, branch)) if !folder.is_empty() && !branch.is_empty() => Ok(Self {
                folder: folder.to_owned(),
                branch: branch.to_owned(),
            }),
            _ => Err(format!(
                "--with-game takes GAME=BRANCH, such as groundsector=formats-upgrade, not {text:?}"
            )),
        }
    }
}

/// A paired game found on this machine: its main checkout, the branch the
/// candidate is verified against and that branch's commit.
#[derive(Debug, Clone, PartialEq)]
pub struct GameCheckout {
    pub game: PairedGame,
    pub main: PathBuf,
    /// The game's own branch, or the `--with-game` branch.
    pub branch: String,
    pub commit: String,
}

impl GameCheckout {
    /// Whether landing moves the game's own branch to `commit`.
    pub fn advances(&self) -> bool {
        self.branch != self.game.branch
    }
}

/// Find every game in `games` beside `steelgum_main`, with the `chosen`
/// branches in place of their own, or say how to fix what is missing.
/// A chosen branch must fast-forward from the game's own branch, so landing
/// can move that branch to it.
pub fn find(
    steelgum_main: &Path,
    games: &[PairedGame],
    chosen: &[GameBranch],
) -> Result<Vec<GameCheckout>, Failure> {
    if let Some(unknown) = chosen
        .iter()
        .find(|choice| !games.iter().any(|game| game.folder == choice.folder))
    {
        let names: Vec<&str> = games.iter().map(|game| game.folder).collect();
        return Err(format!(
            "--with-game names {}, which is not a paired game. Paired games: {}",
            unknown.folder,
            names.join(", ")
        )
        .into());
    }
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
        let own = branch_commit(&main, game.folder, game.branch)?;
        let branch = chosen
            .iter()
            .find(|choice| choice.folder == game.folder)
            .map_or(game.branch, |choice| choice.branch.as_str());
        let commit = branch_commit(&main, game.folder, branch)?;
        if !is_ancestor(&main, &own, &commit)? {
            return Err(format!(
                "{} {branch} does not fast-forward from {} {}, so landing could not move {} \
                 to it. Rebase it first: git -C {} rebase {} {branch}",
                game.folder,
                game.folder,
                game.branch,
                game.branch,
                main.display(),
                game.branch
            )
            .into());
        }
        found.push(GameCheckout {
            game: *game,
            main,
            branch: branch.to_owned(),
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

/// The commit of `branch` in the game at `main`, or how to fetch it.
fn branch_commit(main: &Path, folder: &str, branch: &str) -> Result<String, Failure> {
    let revision = format!("refs/heads/{branch}^{{commit}}");
    git_output(main, &["rev-parse", "--verify", "--quiet", &revision]).map_err(|error| {
        format!(
            "The paired game {folder} at {} has no branch {branch} ({}). Fetch it: \
             git -C {} fetch origin {branch}:{branch}",
            main.display(),
            ErrorChain(&*error),
            main.display()
        )
        .into()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_game_branch() {
        assert_eq!(
            GameBranch::parse("groundsector=formats-upgrade"),
            Ok(GameBranch {
                folder: "groundsector".into(),
                branch: "formats-upgrade".into()
            })
        );
        for bad in ["groundsector", "=b", "g="] {
            assert!(GameBranch::parse(bad).is_err(), "{bad}");
        }
    }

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
        let problem = find(&steelgum, &[game], &[]).unwrap_err().to_string();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(
            problem.contains(&format!(
                "some-game: git clone https://example.com/some-game.git {}",
                root.join("some-game").display()
            )),
            "{problem}"
        );
        assert!(find(&steelgum, &[], &[]).unwrap().is_empty());
        let unknown = GameBranch::parse("other=b").unwrap();
        let problem = find(&steelgum, &[game], &[unknown])
            .unwrap_err()
            .to_string();
        assert!(
            problem.contains("other, which is not a paired game"),
            "{problem}"
        );
    }
}

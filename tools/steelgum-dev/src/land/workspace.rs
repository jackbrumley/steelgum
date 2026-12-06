//! One landing's or check's folder: the candidate Steelgum worktree and a
//! worktree of each paired game beside it, in the layout the games' relative
//! `../steelgum/...` path dependencies expect.
//!
//! ```text
//! ROOT/steelgum        the rebased candidate (named like the main checkout)
//! ROOT/groundsector    each paired game's branch, detached
//! ```
//!
//! Removing the workspace removes every worktree and then `ROOT` itself,
//! once it is empty.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use steelgum_platform::error_chain::ErrorChain;

use super::flow::Failure;
use super::games::GameCheckout;
use super::worktree::Worktree;

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub root: PathBuf,
    pub steelgum: Worktree,
    pub games: Vec<GameWorktree>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameWorktree {
    pub checkout: GameCheckout,
    pub worktree: Worktree,
}

/// Where a workspace's build caches live: Steelgum's, and one folder per game.
#[derive(Debug, Clone, PartialEq)]
pub struct Caches {
    pub steelgum: PathBuf,
    pub games: PathBuf,
}

impl Workspace {
    /// The workspace at `root` for Steelgum's main checkout `main`, named
    /// `name`, and the paired `games`.
    pub fn new(
        root: PathBuf,
        main: &Path,
        name: &str,
        caches: &Caches,
        games: &[GameCheckout],
    ) -> Self {
        let games = games
            .iter()
            .map(|checkout| GameWorktree {
                worktree: Worktree {
                    main: checkout.main.clone(),
                    path: root.join(checkout.game.folder),
                    cache: caches.games.join(checkout.game.folder),
                },
                checkout: checkout.clone(),
            })
            .collect();
        Self {
            steelgum: Worktree {
                main: main.to_path_buf(),
                path: root.join(name),
                cache: caches.steelgum.clone(),
            },
            games,
            root,
        }
    }

    /// Check out the candidate at `commit` and every game at its branch.
    pub fn add(&self, commit: &str) -> Result<(), Failure> {
        self.steelgum.add(commit)?;
        for game in &self.games {
            game.worktree.add(&game.checkout.commit)?;
        }
        Ok(())
    }

    /// The game folders to verify, in list order.
    pub fn game_paths(&self) -> Vec<PathBuf> {
        self.games
            .iter()
            .map(|game| game.worktree.path.clone())
            .collect()
    }

    /// Remove every worktree, then the folder if nothing else is in it.
    pub fn remove(&self) -> Result<(), Failure> {
        for game in &self.games {
            game.worktree.remove()?;
        }
        self.steelgum.remove()?;
        remove_if_empty(&self.root)
    }
}

/// Remove `folder` if it is empty. A folder still in use, or already gone,
/// stays as it is.
pub fn remove_if_empty(folder: &Path) -> Result<(), Failure> {
    match fs::remove_dir(folder) {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(format!(
            "Could not remove {}: {}",
            folder.display(),
            ErrorChain(&error)
        )
        .into()),
    }
}

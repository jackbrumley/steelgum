//! Steelgum's per-user folders: local state, configuration and the home
//! folder. Nothing in them enters a project's Git history.
//!
//! This crate is the only code that reads the platform variables naming
//! these folders (`HOME`, `USERPROFILE`, `XDG_*`, `APPDATA`,
//! `LOCALAPPDATA`, `STEELGUM_STATE_DIR`). The `user-folder-owner` rule in
//! `scripts/hygiene.py` enforces it. It depends on nothing else in
//! Steelgum, so the engine tools, the updater and the apps can all use it.

use std::{
    env,
    ffi::OsString,
    path::{Component, Path, PathBuf},
};

use thiserror::Error;

/// The folder Steelgum keeps inside each platform base folder.
const APP_FOLDER: &str = "steelgum";

#[derive(Debug, Error)]
pub enum FolderError {
    #[error("{0} is not set for this user")]
    Missing(&'static str),
    #[error("{name} must be an absolute path, not {value:?}")]
    Relative { name: &'static str, value: OsString },
    #[error("{0:?} cannot name a game's configuration folder")]
    GameFolder(String),
}

/// The local state folder, for data such as playtest history and recent
/// projects.
///
/// `STEELGUM_STATE_DIR` when set. Otherwise `steelgum` inside
/// `%LOCALAPPDATA%` on Windows, and inside `$XDG_STATE_HOME` (default
/// `~/.local/state`) elsewhere.
pub fn state() -> Result<PathBuf, FolderError> {
    if let Some(folder) = absolute("STEELGUM_STATE_DIR")? {
        return Ok(folder);
    }
    #[cfg(windows)]
    let base = local_app_data()?;
    #[cfg(not(windows))]
    let base = xdg_base("XDG_STATE_HOME", ".local/state")?;
    Ok(base.join(APP_FOLDER))
}

/// The configuration folder, which holds `settings.json` and the update log.
///
/// `%USERPROFILE%\.config\steelgum` on Windows, and `steelgum` inside
/// `$XDG_CONFIG_HOME` (default `~/.config`) elsewhere.
pub fn config() -> Result<PathBuf, FolderError> {
    Ok(config_base()?.join(APP_FOLDER))
}

/// A game's own configuration folder, beside Steelgum's: `game` inside the
/// same base folder, such as `~/.config/groundsector`. It holds the
/// player's settings for that game, such as their key bindings.
///
/// `game` must be a single folder name other than Steelgum's own.
pub fn game_config(game: &str) -> Result<PathBuf, FolderError> {
    let mut components = Path::new(game).components();
    let single = matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(name)), None) if name == game
    );
    if !single || game == APP_FOLDER {
        return Err(FolderError::GameFolder(game.to_owned()));
    }
    Ok(config_base()?.join(game))
}

/// The base configuration folder: `%USERPROFILE%\.config` on Windows, and
/// `$XDG_CONFIG_HOME` (default `~/.config`) elsewhere.
fn config_base() -> Result<PathBuf, FolderError> {
    #[cfg(windows)]
    let base = home()?.join(".config");
    #[cfg(not(windows))]
    let base = xdg_base("XDG_CONFIG_HOME", ".config")?;
    Ok(base)
}

/// The person's home folder: `%USERPROFILE%` on Windows, `$HOME` elsewhere.
pub fn home() -> Result<PathBuf, FolderError> {
    let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    absolute(name)?.ok_or(FolderError::Missing(name))
}

/// `%LOCALAPPDATA%`, where per-user Windows programs are installed.
#[cfg(windows)]
pub fn local_app_data() -> Result<PathBuf, FolderError> {
    absolute("LOCALAPPDATA")?.ok_or(FolderError::Missing("LOCALAPPDATA"))
}

/// An XDG base folder. The XDG Base Directory specification names the
/// folder under home to use when the variable is unset or empty.
#[cfg(not(windows))]
fn xdg_base(name: &'static str, default_in_home: &str) -> Result<PathBuf, FolderError> {
    match absolute(name)? {
        Some(folder) => Ok(folder),
        None => Ok(home()?.join(default_in_home)),
    }
}

/// The variable as an absolute path: `None` when it is unset or empty, and
/// an error when it holds a relative path.
fn absolute(name: &'static str) -> Result<Option<PathBuf>, FolderError> {
    parse_absolute(name, env::var_os(name))
}

fn parse_absolute(
    name: &'static str,
    value: Option<OsString>,
) -> Result<Option<PathBuf>, FolderError> {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let path = PathBuf::from(&value);
    if path.is_absolute() {
        Ok(Some(path))
    } else {
        Err(FolderError::Relative { name, value })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_and_empty_variables_are_absent() {
        assert!(matches!(parse_absolute("HOME", None), Ok(None)));
        assert!(matches!(
            parse_absolute("HOME", Some(OsString::new())),
            Ok(None)
        ));
    }

    #[test]
    fn relative_paths_are_reported() {
        let result = parse_absolute("XDG_STATE_HOME", Some("relative/state".into()));
        assert!(matches!(
            result,
            Err(FolderError::Relative {
                name: "XDG_STATE_HOME",
                ..
            })
        ));
    }

    #[test]
    fn a_game_folder_is_one_name_other_than_steelgum() {
        for game in ["", ".", "..", "a/b", "/games", APP_FOLDER] {
            assert!(
                matches!(game_config(game), Err(FolderError::GameFolder(_))),
                "{game:?}"
            );
        }
    }

    #[test]
    fn absolute_paths_are_kept() {
        let folder = env::temp_dir();
        let parsed = parse_absolute("HOME", Some(folder.clone().into_os_string()));
        assert_eq!(parsed.expect("absolute path"), Some(folder));
    }
}

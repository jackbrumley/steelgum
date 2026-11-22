//! The per-user folder for Steelgum's local state, such as playtest history.
//! Nothing in it enters a project's Git history.

use std::path::PathBuf;

/// `STEELGUM_STATE_DIR` when set, otherwise the platform's local state folder.
pub fn directory() -> Option<PathBuf> {
    let override_directory = std::env::var_os("STEELGUM_STATE_DIR").map(PathBuf::from);
    #[cfg(windows)]
    let directory = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let directory = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state")));
    override_directory.or_else(|| directory.map(|directory| directory.join("steelgum")))
}

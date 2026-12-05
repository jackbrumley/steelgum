//! The per-user folders the editor reads and writes: local state (recent
//! projects, sidebar widths, playtest history, review flags) and
//! configuration (`settings.json`).
//!
//! Every editor path to these folders goes through this module. Test builds
//! get one private temporary pair per test process instead, so no test can
//! read or overwrite the person's recent projects or settings.

use std::path::PathBuf;

use anyhow::Result;

/// The local state folder, or `None` when the platform names none. The
/// reason is logged, since callers report only that the folder is missing.
#[cfg(not(test))]
pub(crate) fn state() -> Option<PathBuf> {
    match steelgum_platform::user_folders::state() {
        Ok(folder) => Some(folder),
        Err(error) => {
            steelgum_platform::log::error(format_args!(
                "No Steelgum state folder: {}",
                steelgum_platform::error_chain::ErrorChain(&error)
            ));
            None
        }
    }
}

/// The configuration folder that holds `settings.json`.
#[cfg(not(test))]
pub(crate) fn config() -> Result<PathBuf> {
    Ok(steelgum_platform::user_folders::config()?)
}

#[cfg(test)]
pub(crate) fn state() -> Option<PathBuf> {
    Some(isolated::folders().state.clone())
}

#[cfg(test)]
pub(crate) fn config() -> Result<PathBuf> {
    Ok(isolated::folders().config.clone())
}

#[cfg(test)]
mod isolated {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    pub(super) struct Folders {
        pub(super) state: PathBuf,
        pub(super) config: PathBuf,
        _root: tempfile::TempDir,
    }

    /// One temporary state and configuration folder for this test process.
    pub(super) fn folders() -> &'static Folders {
        static FOLDERS: OnceLock<Folders> = OnceLock::new();
        FOLDERS.get_or_init(|| {
            let root = tempfile::Builder::new()
                .prefix("steelgum-test-user-")
                .tempdir()
                .expect("tests need a temporary user folder");
            Folders {
                state: root.path().join("state"),
                config: root.path().join("config"),
                _root: root,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Tests share these folders, so they must never be the person's own.
    #[test]
    fn tests_use_private_temporary_folders() {
        let temporary = std::env::temp_dir().canonicalize().unwrap();
        for folder in [state().unwrap(), config().unwrap()] {
            let parent = folder.parent().unwrap().parent().unwrap();
            assert_eq!(
                parent.canonicalize().unwrap(),
                temporary,
                "{}",
                folder.display()
            );
        }
        if let Ok(real) = steelgum_platform::user_folders::state() {
            assert_ne!(state().unwrap(), real);
        }
        if let Ok(real) = steelgum_platform::user_folders::config() {
            assert_ne!(config().unwrap(), real);
        }
    }

    /// Only this module may name the real folders, so the test isolation
    /// above covers every editor path to them.
    #[test]
    fn only_this_module_reaches_the_real_folders() {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut offenders = Vec::new();
        visit(&source, &mut |path, text| {
            let own = path.ends_with("user_dirs.rs");
            if !own && text.contains("steelgum_platform::user_folders") {
                offenders.push(path.display().to_string());
            }
        });
        assert!(
            offenders.is_empty(),
            "Use crate::user_dirs instead of the real user folders in {offenders:?}"
        );
    }

    fn visit(folder: &Path, check: &mut impl FnMut(&Path, &str)) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, check);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                check(&path, &std::fs::read_to_string(&path).unwrap());
            }
        }
    }
}

//! Where a dependency is: the path set in Settings, then the search path,
//! then the places its installers use.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::Version;
use super::guidance::Os;

/// The folders and search paths a lookup reads, gathered once so a test
/// can supply its own.
#[derive(Clone, Debug)]
pub struct Environment {
    pub os: Os,
    /// The file system root that absolute install locations start from.
    pub root: PathBuf,
    /// `PATH`.
    pub search_path: Option<OsString>,
    /// `PKG_CONFIG_PATH`.
    pub pkg_config_path: Option<OsString>,
    /// `RUSTC_WRAPPER` or `CARGO_BUILD_RUSTC_WRAPPER`, by name, when set.
    pub rustc_wrapper: Option<(&'static str, String)>,
    pub home: Option<PathBuf>,
    /// `CARGO_HOME`, where rustup puts `cargo` and `rustup`.
    pub cargo_home: Option<PathBuf>,
    /// `%ProgramFiles%` on Windows.
    pub program_files: Option<PathBuf>,
    /// `%LOCALAPPDATA%` on Windows.
    pub local_app_data: Option<PathBuf>,
}

impl Environment {
    /// No search path and no folders, for a test to fill in.
    pub fn empty(os: Os) -> Self {
        Self {
            os,
            root: system_root(os),
            search_path: None,
            pkg_config_path: None,
            rustc_wrapper: None,
            home: None,
            cargo_home: None,
            program_files: None,
            local_app_data: None,
        }
    }

    /// This process's environment. A folder that cannot be read is left
    /// out of the search and logged, so the report still covers the rest.
    pub fn current() -> Self {
        let home = match steelgum_platform::user_folders::home() {
            Ok(home) => Some(home),
            Err(error) => {
                steelgum_platform::log::warn(format_args!(
                    "The dependency check skips install locations in the home folder: {}",
                    steelgum_platform::error_chain::ErrorChain(&error)
                ));
                None
            }
        };
        let cargo_home = match std::env::var_os("CARGO_HOME") {
            Some(folder) if !folder.is_empty() => Some(PathBuf::from(folder)),
            // rustup's documented default when CARGO_HOME is unset.
            _ => home.as_ref().map(|home| home.join(".cargo")),
        };
        Self {
            os: Os::CURRENT,
            root: system_root(Os::CURRENT),
            search_path: std::env::var_os("PATH"),
            pkg_config_path: std::env::var_os("PKG_CONFIG_PATH"),
            rustc_wrapper: ["RUSTC_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER"]
                .into_iter()
                .find_map(|name| {
                    let value = std::env::var_os(name)?;
                    Some((name, value.to_string_lossy().into_owned()))
                }),
            home,
            cargo_home,
            program_files: std::env::var_os("ProgramFiles").map(PathBuf::from),
            local_app_data: local_app_data(),
        }
    }

    fn base(&self, base: Base) -> Option<PathBuf> {
        match base {
            Base::Root => Some(self.root.clone()),
            Base::Home => self.home.clone(),
            Base::CargoHome => self.cargo_home.clone(),
            Base::ProgramFiles => self.program_files.clone(),
            Base::LocalAppData => self.local_app_data.clone(),
        }
    }
}

fn system_root(os: Os) -> PathBuf {
    match os {
        Os::Linux => PathBuf::from("/"),
        Os::Windows => PathBuf::from("C:\\"),
    }
}

#[cfg(windows)]
fn local_app_data() -> Option<PathBuf> {
    match steelgum_platform::user_folders::local_app_data() {
        Ok(folder) => Some(folder),
        Err(error) => {
            steelgum_platform::log::warn(format_args!(
                "The dependency check skips install locations in the local app data folder: {}",
                steelgum_platform::error_chain::ErrorChain(&error)
            ));
            None
        }
    }
}

#[cfg(not(windows))]
fn local_app_data() -> Option<PathBuf> {
    None
}

/// The folder a known install location starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Base {
    /// The file system root.
    Root,
    Home,
    CargoHome,
    ProgramFiles,
    LocalAppData,
}

/// A place an installer puts a dependency.
#[derive(Clone, Copy, Debug)]
pub enum KnownPath {
    /// A fixed path under `base`, written with `/`.
    At { base: Base, path: &'static str },
    /// `file` inside each folder of `base/parent` whose name starts with
    /// `prefix`, newest version first, such as `Blender 4.2/blender.exe`.
    Newest {
        base: Base,
        parent: &'static str,
        prefix: &'static str,
        file: &'static str,
    },
}

impl KnownPath {
    pub const fn at(base: Base, path: &'static str) -> Self {
        Self::At { base, path }
    }

    pub const fn newest(
        base: Base,
        parent: &'static str,
        prefix: &'static str,
        file: &'static str,
    ) -> Self {
        Self::Newest {
            base,
            parent,
            prefix,
            file,
        }
    }

    /// The candidate files, best first.
    fn candidates(&self, environment: &Environment) -> Vec<PathBuf> {
        match *self {
            Self::At { base, path } => match environment.base(base) {
                Some(folder) => vec![join(&folder, path)],
                None => Vec::new(),
            },
            Self::Newest {
                base,
                parent,
                prefix,
                file,
            } => match environment.base(base) {
                Some(folder) => newest_first(&join(&folder, parent), prefix, file),
                None => Vec::new(),
            },
        }
    }
}

fn join(folder: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(folder.to_owned(), |path, part| path.join(part))
}

/// `file` in each folder of `parent` named `prefix...`, the highest version
/// in the name first. An unreadable or missing `parent` has no candidates.
fn newest_first(parent: &Path, prefix: &str, file: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return Vec::new();
    };
    let mut folders: Vec<(Option<Version>, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let rest = name.strip_prefix(prefix)?;
            let version = Version::parse(
                rest.trim_start_matches(|character: char| !character.is_ascii_digit()),
            );
            Some((version, entry.path().join(file)))
        })
        .collect();
    folders.sort_by(|left, right| right.0.cmp(&left.0));
    folders.into_iter().map(|(_, path)| path).collect()
}

/// Whether `path` is a file this system can run.
pub(super) fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// The first file named `name` in the folders of a search path.
pub(super) fn on_search_path(
    search_path: Option<&OsString>,
    name: &str,
    accept: fn(&Path) -> bool,
) -> Option<PathBuf> {
    std::env::split_paths(search_path?)
        .filter(|folder| !folder.as_os_str().is_empty())
        .map(|folder| folder.join(name))
        .find(|path| accept(path))
}

/// The first known install location of a dependency that holds a file
/// `accept` takes.
pub(super) fn in_known_places(
    known: &[(Os, KnownPath)],
    environment: &Environment,
    accept: fn(&Path) -> bool,
) -> Option<PathBuf> {
    known
        .iter()
        .filter(|(os, _)| *os == environment.os)
        .flat_map(|(_, place)| place.candidates(environment))
        .find(|path| accept(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_versioned_folder_comes_first() {
        let root = tempfile::tempdir().expect("a temporary folder");
        for name in ["Blender 4.2", "Blender 4.10", "Blender 3.6", "Other"] {
            std::fs::create_dir(root.path().join(name)).expect("a folder");
        }
        let found = newest_first(root.path(), "Blender", "blender.exe");
        let names: Vec<_> = found
            .iter()
            .map(|path| {
                path.parent()
                    .and_then(Path::file_name)
                    .expect("a folder name")
            })
            .collect();
        assert_eq!(names, ["Blender 4.10", "Blender 4.2", "Blender 3.6"]);
        assert!(newest_first(&root.path().join("missing"), "Blender", "blender.exe").is_empty());
    }

    #[test]
    fn known_paths_resolve_under_their_base() {
        let mut environment = Environment::empty(Os::Windows);
        let place = KnownPath::at(Base::ProgramFiles, "Git/cmd/git.exe");
        assert!(place.candidates(&environment).is_empty());
        environment.program_files = Some(PathBuf::from("C:\\Program Files"));
        assert_eq!(
            place.candidates(&environment),
            [PathBuf::from("C:\\Program Files")
                .join("Git")
                .join("cmd")
                .join("git.exe")]
        );
    }
}

//! Whether Cargo runs a program as its `rustc` wrapper: the
//! `RUSTC_WRAPPER` or `CARGO_BUILD_RUSTC_WRAPPER` variable, or
//! `build.rustc-wrapper` in the user's Cargo config.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use super::Environment;
use steelgum_platform::error_chain::ErrorChain;

/// The wrapper Cargo would use, and where that choice was made.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Wrapper {
    pub(super) program: String,
    pub(super) source: String,
}

/// The rustc wrapper Cargo would use for a build in no particular project.
/// A project's own `.cargo/config.toml` can still override it.
pub(super) fn rustc_wrapper(environment: &Environment) -> Result<Option<Wrapper>, String> {
    if let Some((name, value)) = &environment.rustc_wrapper {
        return Ok(Some(Wrapper {
            program: value.clone(),
            source: format!("the {name} variable"),
        }));
    }
    let Some(cargo_home) = &environment.cargo_home else {
        return Ok(None);
    };
    // Cargo reads `config.toml`, or the older name `config` when that is
    // the only file present.
    for name in ["config.toml", "config"] {
        let path = cargo_home.join(name);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                return Ok(wrapper_setting(&text).map(|program| Wrapper {
                    program,
                    source: path.display().to_string(),
                }));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(format!(
                    "could not read {}: {}",
                    path.display(),
                    ErrorChain(&error)
                ));
            }
        }
    }
    Ok(None)
}

/// Whether `program` names the executable whose file stem is `stem`, such
/// as `sccache` or `/home/me/.cargo/bin/sccache.exe`.
pub(super) fn names(program: &str, stem: &str) -> bool {
    Path::new(program).file_stem() == Some(OsStr::new(stem))
}

/// `build.rustc-wrapper` in a Cargo config file: under a `[build]` table, or
/// as a dotted key at the top level.
fn wrapper_setting(text: &str) -> Option<String> {
    let mut table = String::new();
    for line in text.lines() {
        let line = line.split('#').next().map_or("", str::trim);
        if let Some(header) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            table = header.trim().to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let wrapper = (table == "build" && key == "rustc-wrapper")
            || (table.is_empty() && key == "build.rustc-wrapper");
        if wrapper {
            return Some(value.trim().trim_matches(['"', '\'']).to_owned());
        }
    }
    None
}

/// The user's Cargo config folder, for messages.
pub(super) fn config_file(environment: &Environment) -> PathBuf {
    match &environment.cargo_home {
        Some(folder) => folder.join("config.toml"),
        None => PathBuf::from("~/.cargo/config.toml"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dependencies::Os;

    #[test]
    fn reads_the_wrapper_from_a_build_table_or_a_dotted_key() {
        assert_eq!(
            wrapper_setting(
                "[net]\nretry = 2\n\n[build]\nrustc-wrapper = \"/home/me/.cargo/bin/sccache\" # cache\n"
            ),
            Some("/home/me/.cargo/bin/sccache".to_owned())
        );
        assert_eq!(
            wrapper_setting("build.rustc-wrapper = 'sccache'\n"),
            Some("sccache".to_owned())
        );
        assert_eq!(
            wrapper_setting("[target.x86_64]\nrustc-wrapper = \"sccache\"\n"),
            None
        );
        assert_eq!(wrapper_setting(""), None);
        assert!(names("/home/me/.cargo/bin/sccache", "sccache"));
        assert!(names("sccache.exe", "sccache"));
        assert!(!names("/usr/bin/ccache", "sccache"));
    }

    #[test]
    fn the_variable_wins_over_the_config_file() -> Result<(), String> {
        let folder = tempfile::tempdir().map_err(|error| error.to_string())?;
        std::fs::write(
            folder.path().join("config.toml"),
            "[build]\nrustc-wrapper = \"sccache\"\n",
        )
        .map_err(|error| error.to_string())?;
        let mut environment = Environment::empty(Os::Linux);
        assert_eq!(rustc_wrapper(&environment)?, None);
        environment.cargo_home = Some(folder.path().to_owned());
        let wrapper = rustc_wrapper(&environment)?.expect("the config sets one");
        assert_eq!(wrapper.program, "sccache");
        assert!(wrapper.source.ends_with("config.toml"));
        environment.rustc_wrapper = Some(("RUSTC_WRAPPER", String::new()));
        let wrapper = rustc_wrapper(&environment)?.expect("the variable sets one");
        assert_eq!(wrapper.source, "the RUSTC_WRAPPER variable");
        Ok(())
    }
}

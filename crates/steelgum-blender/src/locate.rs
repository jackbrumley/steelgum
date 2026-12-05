//! Finding Blender and checking its version.
//!
//! This is the one seam where the runner learns which Blender to start:
//! the configured path, then `blender` on `PATH`. When Steelgum gains a
//! single owner for external tools, it replaces [`locate`] and nothing else.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use steelgum::job::{JobControl, spawn, wait};

/// The oldest Blender the step scripts support. They use the Principled
/// BSDF of Blender 4.0 (its `Specular IOR Level` and `Emission Color`
/// sockets), the mesh and normals API of 4.1 (no `use_auto_smooth`), and
/// node group interfaces from 4.0. 4.2 is the first long-term release
/// with all of these. The scripts are tested with Blender 5.3.0.
pub const MINIMUM_VERSION: BlenderVersion = BlenderVersion {
    major: 4,
    minor: 2,
    patch: 0,
};
/// Where to get Blender, for error messages.
pub const DOWNLOAD_URL: &str = "https://www.blender.org/download/";
const VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// A Blender release number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct BlenderVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl fmt::Display for BlenderVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// A Blender executable that is new enough.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Blender {
    pub path: PathBuf,
    pub version: BlenderVersion,
}

/// Where the runner looked, for the error when Blender is not found.
#[derive(Debug, thiserror::Error)]
pub enum LocateError {
    #[error(
        "Blender {MINIMUM_VERSION} or newer is needed to run recipes, and no `blender` is on PATH. Install it from {DOWNLOAD_URL}, then put it on PATH or set its path in Steelgum's settings (tools.blender)"
    )]
    NotFound,
    #[error(
        "the configured Blender {0} does not exist. Install Blender {MINIMUM_VERSION} or newer from {DOWNLOAD_URL} and set tools.blender in Steelgum's settings to its executable"
    )]
    ConfiguredMissing(PathBuf),
    #[error("could not start Blender at {path} to read its version")]
    Start {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error(
        "{path} did not report a Blender version ({output:?}). Recipes need Blender {MINIMUM_VERSION} or newer from {DOWNLOAD_URL}"
    )]
    UnknownVersion { path: PathBuf, output: String },
    #[error(
        "Blender {found} at {path} is too old: recipes need Blender {MINIMUM_VERSION} or newer. Install it from {DOWNLOAD_URL}"
    )]
    TooOld {
        path: PathBuf,
        found: BlenderVersion,
    },
}

/// Find Blender: the configured executable when one is set, otherwise
/// `blender` on `PATH`. Either way it must report version
/// [`MINIMUM_VERSION`] or newer.
pub fn locate(configured: Option<&Path>) -> Result<Blender, LocateError> {
    let path = match configured {
        Some(path) if path.is_file() => path.to_owned(),
        Some(path) => return Err(LocateError::ConfiguredMissing(path.to_owned())),
        None => on_path(std::env::var_os("PATH")).ok_or(LocateError::NotFound)?,
    };
    let output = version_output(&path)?;
    let version = parse_version(&output).ok_or_else(|| LocateError::UnknownVersion {
        path: path.clone(),
        output: output.trim().chars().take(200).collect(),
    })?;
    if version < MINIMUM_VERSION {
        return Err(LocateError::TooOld {
            path,
            found: version,
        });
    }
    Ok(Blender { path, version })
}

/// The first `blender` executable in a `PATH` value.
fn on_path(path: Option<OsString>) -> Option<PathBuf> {
    let name = format!("blender{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&path?)
        .map(|folder| folder.join(&name))
        .find(|candidate| candidate.is_file())
}

fn version_output(path: &Path) -> Result<String, LocateError> {
    let start = |source| LocateError::Start {
        path: path.to_owned(),
        source,
    };
    let mut command = Command::new(path);
    command
        .args(["--factory-startup", "--version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = spawn(&mut command).map_err(start)?;
    let mut stdout = child.stdout.take().ok_or_else(|| {
        start(std::io::Error::other(
            "Blender's standard output is unavailable",
        ))
    })?;
    let control = JobControl::default();
    control.limit(VERSION_TIMEOUT);
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut stdout, &mut text).map(|_| text)
    });
    wait(&mut child, &control).map_err(start)?;
    reader
        .join()
        .map_err(|_| start(std::io::Error::other("the version reader stopped")))?
        .map_err(start)
}

/// Read `Blender 5.3.0` (or `Blender 4.2.3 LTS`) from `blender --version`.
fn parse_version(output: &str) -> Option<BlenderVersion> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("Blender "))?;
    let number = line.strip_prefix("Blender ")?.split_whitespace().next()?;
    let mut parts = number.split('.').map(str::parse::<u32>);
    let major = parts.next()?.ok()?;
    let minor = parts.next()?.ok()?;
    let patch = parts.next()?.ok()?;
    Some(BlenderVersion {
        major,
        minor,
        patch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_release_numbers_and_checks_the_minimum() {
        let version = |text| parse_version(text);
        assert_eq!(
            version("Blender 5.3.0\n\tbuild date: 2026-11-10"),
            Some(BlenderVersion {
                major: 5,
                minor: 3,
                patch: 0
            })
        );
        assert_eq!(
            version("Blender 4.2.3 LTS").map(|v| v.to_string()),
            Some("4.2.3".into())
        );
        assert!(version("Blender 4.1").is_none());
        assert!(version("not blender").is_none());
        assert!(version("Blender x.y").is_none());
        assert!(version("Blender 4.1.9").unwrap() < MINIMUM_VERSION);
    }

    #[test]
    fn a_missing_configured_blender_names_the_setting_and_the_download() {
        let error = locate(Some(Path::new("/no/such/blender"))).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("tools.blender"), "{message}");
        assert!(message.contains(DOWNLOAD_URL), "{message}");
        assert!(message.contains("4.2.0"), "{message}");
        let empty = on_path(Some(OsString::from("/no/such/folder")));
        assert!(empty.is_none());
    }
}

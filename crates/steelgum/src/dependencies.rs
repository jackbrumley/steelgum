//! The external tools and libraries Steelgum features rely on: which are
//! needed and why, the minimum version, how to find each one and how to
//! install it on this computer.
//!
//! This module is the one owner of that knowledge. The editor's launch
//! check and Setup page, `steelgum --check-setup`, the `setup` block of
//! `steelgum_status`, and every feature that starts an external tool go
//! through it:
//!
//! - [`check_all`] checks every dependency for a report.
//! - [`locate`] finds one dependency for a feature about to use it, and
//!   returns a [`NeedsSetup`] error naming the dependency and its install
//!   steps when it is missing, too old or broken.
//! - [`needs_setup`] wraps a failure to start a tool, such as Git or Cargo
//!   not being on `PATH`, in the same guidance.
//!
//! A dependency is found in this order: the path the person set in
//! Settings → Setup, then `PATH`, then the places its installers use on
//! this operating system. A path set in Settings that does not work is
//! reported as broken; the search does not quietly move on.

use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

mod cargo_config;
mod guidance;
pub mod launch;
mod locate;
mod probe;
mod registry;
mod report;
mod toolchain;
mod version;

pub use guidance::{Download, Guidance, InstallCommand, Os, Step};
pub use locate::{Base, Environment, KnownPath};
pub use probe::RendererProbe;
pub use registry::{Category, Dependency, Feature, InUse, Minimum, Probe, REGISTRY, Requirement};
pub use report::{Entry, Install, Report, readme_section};
pub use toolchain::{RustPin, ToolchainError};
pub use version::Version;

/// Where to point a person who needs to install or fix a dependency.
pub const SETUP_HINT: &str = "Open Settings → Setup in the Steelgum editor, or run `steelgum --check-setup`, for the install steps";

/// A stable ID for each dependency. Settings and reports use the
/// snake-case form, such as `gpu_driver`.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DependencyId {
    Git,
    GpuDriver,
    Rustup,
    Cargo,
    Alsa,
    Blender,
    Sccache,
    Python,
}

impl DependencyId {
    /// The snake-case ID used in settings, reports and commands.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Git => "git",
            Self::GpuDriver => "gpu_driver",
            Self::Rustup => "rustup",
            Self::Cargo => "cargo",
            Self::Alsa => "alsa",
            Self::Blender => "blender",
            Self::Sccache => "sccache",
            Self::Python => "python",
        }
    }

    /// The ID an argument or a settings file names.
    pub fn parse(text: &str) -> Option<Self> {
        REGISTRY
            .iter()
            .map(|dependency| dependency.id)
            .find(|id| id.as_str() == text)
    }

    /// This dependency's registry entry.
    pub fn dependency(self) -> &'static Dependency {
        registry::entry(self)
    }
}

impl fmt::Display for DependencyId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Paths the person set in Settings → Setup, by dependency.
pub type Overrides = BTreeMap<DependencyId, PathBuf>;

/// Where a found dependency is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Location {
    /// An executable or a library's description file.
    File(PathBuf),
    /// A GPU adapter, which has no file.
    Adapter(String),
}

impl fmt::Display for Location {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(path) => write!(formatter, "{}", path.display()),
            Self::Adapter(name) => formatter.write_str(name),
        }
    }
}

/// The result of checking one dependency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Status {
    /// Installed and new enough. `version` is the tool's own version, or
    /// the GPU driver's description.
    Found {
        version: String,
        #[serde(rename = "path")]
        location: Location,
    },
    /// Installed, but older than Steelgum needs.
    TooOld {
        found: Version,
        minimum: Version,
        #[serde(rename = "path")]
        location: Location,
    },
    /// Not in Settings, on `PATH` or in any known install location.
    Missing,
    /// Present but unusable: it would not run, its version could not be
    /// read, or the path set in Settings does not exist.
    Broken {
        reason: String,
        #[serde(rename = "path")]
        location: Option<Location>,
    },
}

impl Status {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Found { .. })
    }

    /// One line describing the result, such as `found 2.43.0 at /usr/bin/git`.
    pub fn summary(&self) -> String {
        match self {
            Self::Found { version, location } => format!("found {version} at {location}"),
            Self::TooOld {
                found,
                minimum,
                location,
            } => format!("version {found} at {location} is older than the minimum {minimum}"),
            Self::Missing => "not found".to_owned(),
            Self::Broken {
                reason,
                location: Some(location),
            } => format!("{location} does not work: {reason}"),
            Self::Broken {
                reason,
                location: None,
            } => format!("does not work: {reason}"),
        }
    }
}

/// What a check needs to know about this computer and the open project.
pub struct Context {
    pub environment: Environment,
    pub overrides: Overrides,
    /// The Rust version the open project pins, or Steelgum's own.
    pub rust: RustPin,
}

/// Check every dependency that applies to this operating system.
/// `renderer` is what happened when the front end started a GPU renderer:
/// only a renderer's own start-up can tell whether the driver works.
pub fn check_all(context: &Context, renderer: &RendererProbe) -> Report {
    let entries = REGISTRY
        .iter()
        .filter(|dependency| dependency.applies_to(context.environment.os))
        .map(|dependency| {
            let status = match dependency.probe {
                Probe::Renderer => probe::renderer_status(renderer),
                Probe::Executable { .. } | Probe::PkgConfig { .. } => {
                    probe::check(dependency, context)
                }
            };
            Entry::new(dependency, status, context)
        })
        .collect();
    Report::new(context.environment.os, context.rust.clone(), entries)
}

/// Check one program or library. The GPU driver has no file; its status
/// comes from a renderer's start-up in [`check_all`].
pub fn check(id: DependencyId, context: &Context) -> Status {
    probe::check(id.dependency(), context)
}

/// A dependency that a feature is about to use: its executable or file and
/// its version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Found {
    pub path: PathBuf,
    pub version: String,
}

/// Find a dependency that a feature needs now, such as Blender for a
/// recipe. The error names the dependency, what is wrong, what it is for
/// and how to install it on this computer.
pub fn locate(id: DependencyId, context: &Context) -> Result<Found, NeedsSetup> {
    match check(id, context) {
        Status::Found {
            version,
            location: Location::File(path),
        } => Ok(Found { path, version }),
        status => Err(NeedsSetup::new(
            id,
            status.summary(),
            context.environment.os,
            &context.rust,
        )),
    }
}

/// A feature could not use a dependency. The message names the
/// dependency, what it is for and where the install steps are; the source,
/// when there is one, is why starting it failed.
#[derive(Debug, Error)]
#[error("{name} {problem}. Steelgum needs it to {purpose}.\n{guidance}{SETUP_HINT}.")]
pub struct NeedsSetup {
    pub id: DependencyId,
    name: &'static str,
    problem: String,
    purpose: String,
    guidance: String,
    #[source]
    source: Option<Box<dyn Error + Send + Sync>>,
}

impl NeedsSetup {
    fn new(id: DependencyId, problem: String, os: Os, rust: &RustPin) -> Self {
        let dependency = id.dependency();
        let guidance = match dependency.guidance_for(os) {
            Some(guidance) => guidance.text(rust),
            // Only a dependency that does not apply to this system lacks
            // steps for it, and nothing on this system asks for one.
            None => String::new(),
        };
        Self {
            id,
            name: dependency.name,
            problem,
            purpose: dependency.purpose(),
            guidance,
            source: None,
        }
    }
}

/// Wrap a failure to start a dependency's program, such as `cargo` or
/// `git` missing from `PATH`, in its install guidance for this computer.
pub fn needs_setup(id: DependencyId, source: std::io::Error) -> NeedsSetup {
    let problem = if source.kind() == std::io::ErrorKind::NotFound {
        "could not be found"
    } else {
        "could not be started"
    };
    let mut error = NeedsSetup::new(id, problem.to_owned(), Os::CURRENT, &RustPin::steelgum());
    error.source = Some(Box::new(source));
    error
}

/// The GPU renderer could not start, so a feature that draws cannot run.
pub fn renderer_unavailable(reason: &str) -> NeedsSetup {
    NeedsSetup::new(
        DependencyId::GpuDriver,
        format!("could not start a renderer: {reason}"),
        Os::CURRENT,
        &RustPin::steelgum(),
    )
}

#[cfg(test)]
mod tests;

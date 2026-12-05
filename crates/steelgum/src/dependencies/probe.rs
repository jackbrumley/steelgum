//! Checking one dependency: find it, read its version and compare it with
//! the minimum.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::cargo_config;
use super::locate::{in_known_places, is_executable, on_search_path};
use super::registry::InUse;
use super::{Context, Dependency, Location, Probe, Status, Version};
use steelgum_platform::error_chain::ErrorChain;

/// How long a program may take to print its version. Blender's first start
/// on a new machine can take several seconds.
const VERSION_TIMEOUT: Duration = Duration::from_secs(30);

/// What happened when the front end started a GPU renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RendererProbe {
    /// A renderer started on this adapter and driver.
    Started {
        adapter: String,
        driver: String,
        /// The adapter draws on the CPU, such as Mesa's llvmpipe: it works,
        /// but slowly.
        software: bool,
    },
    /// No renderer could start.
    Failed { reason: String },
}

/// Check a dependency that is a file. A renderer is checked by starting
/// one, in `check_all`.
pub(super) fn check(dependency: &Dependency, context: &Context) -> Status {
    let path = match find(dependency, context) {
        Ok(path) => path,
        Err(status) => return status,
    };
    let minimum = dependency.minimum.resolve(&context.rust);
    match dependency.probe {
        Probe::Executable {
            program,
            version_arguments,
            version_prefix,
            pinned_rust,
            in_use,
            ..
        } => {
            let variables: Vec<(&str, String)> = if pinned_rust {
                // Ask rustup for the project's toolchain without
                // installing it, so the check never downloads anything.
                vec![
                    ("RUSTUP_TOOLCHAIN", context.rust.channel().to_owned()),
                    ("RUSTUP_AUTO_INSTALL", "0".to_owned()),
                ]
            } else {
                Vec::new()
            };
            let invocation = format!("{program} {}", version_arguments.join(" "));
            match run_report(&path, version_arguments, &variables, &invocation) {
                Ok(report) => {
                    let status = compare(
                        Version::after_prefix(&report, version_prefix),
                        &report,
                        &invocation,
                        minimum,
                        path,
                    );
                    match in_use {
                        InUse::Always => status,
                        InUse::RustcWrapper => as_rustc_wrapper(status, program, context),
                    }
                }
                Err(reason) => Status::Broken {
                    reason,
                    location: Some(Location::File(path)),
                },
            }
        }
        Probe::PkgConfig { file, .. } => match std::fs::read_to_string(&path) {
            Ok(text) => compare(
                Version::after_prefix(&text, "Version: "),
                &text,
                file,
                minimum,
                path,
            ),
            Err(error) => Status::Broken {
                reason: format!("could not read it: {}", ErrorChain(&error)),
                location: Some(Location::File(path)),
            },
        },
        Probe::Renderer => not_a_file(),
    }
}

/// A found program that only helps when Cargo runs it as its rustc
/// wrapper, such as sccache, is broken until Cargo is set to.
fn as_rustc_wrapper(status: Status, program: &str, context: &Context) -> Status {
    let Status::Found { location, .. } = &status else {
        return status;
    };
    let environment = &context.environment;
    let reason = match cargo_config::rustc_wrapper(environment) {
        Ok(Some(wrapper)) if cargo_config::names(&wrapper.program, program) => return status,
        Ok(Some(wrapper)) => format!(
            "installed, but Cargo's rustc wrapper is {:?}, set by {}",
            wrapper.program, wrapper.source
        ),
        Ok(None) => format!(
            "installed, but Cargo does not use it: add `[build]` with `rustc-wrapper = \"{program}\"` to {}",
            cargo_config::config_file(environment).display()
        ),
        Err(reason) => reason,
    };
    Status::Broken {
        reason,
        location: Some(location.clone()),
    }
}

/// The GPU driver asked for as a file, which it is not.
fn not_a_file() -> Status {
    Status::Broken {
        reason: "a GPU driver is checked by starting a renderer, not found as a file".to_owned(),
        location: None,
    }
}

/// Where a dependency's file is: the path set in Settings, then the search
/// path, then the known install locations. A path set in Settings that is
/// not a usable file is broken: the search does not pass over the person's
/// choice. A renderer has no file, so it is never found this way.
pub(super) fn find(dependency: &Dependency, context: &Context) -> Result<PathBuf, Status> {
    let environment = &context.environment;
    let (accept, search_path, name, known): (fn(&Path) -> bool, _, _, _) = match dependency.probe {
        Probe::Executable { program, known, .. } => (
            is_executable,
            environment.search_path.as_ref(),
            environment.os.executable(program),
            known,
        ),
        Probe::PkgConfig { file, known } => (
            Path::is_file,
            environment.pkg_config_path.as_ref(),
            file.to_owned(),
            known,
        ),
        Probe::Renderer => return Err(not_a_file()),
    };
    if let Some(path) = context.overrides.get(&dependency.id) {
        return if accept(path) {
            Ok(path.clone())
        } else {
            Err(Status::Broken {
                reason: "the path set in Settings → Setup is not a file Steelgum can use"
                    .to_owned(),
                location: Some(Location::File(path.clone())),
            })
        };
    }
    on_search_path(search_path, &name, accept)
        .or_else(|| in_known_places(known, environment, accept))
        .ok_or(Status::Missing)
}

fn compare(
    version: Option<Version>,
    report: &str,
    source: &str,
    minimum: Option<Version>,
    path: PathBuf,
) -> Status {
    let location = Location::File(path);
    let Some(found) = version else {
        return Status::Broken {
            reason: format!(
                "could not read a version from `{source}`, which said: {}",
                first_line(report)
            ),
            location: Some(location),
        };
    };
    match minimum {
        Some(minimum) if found < minimum => Status::TooOld {
            found,
            minimum,
            location,
        },
        _ => Status::Found {
            version: found.to_string(),
            location,
        },
    }
}

pub(super) fn renderer_status(probe: &RendererProbe) -> Status {
    match probe {
        RendererProbe::Started {
            adapter,
            driver,
            software,
        } => Status::Found {
            version: if *software {
                format!("{driver} (software rendering, which is slow)")
            } else {
                driver.clone()
            },
            location: Location::Adapter(adapter.clone()),
        },
        RendererProbe::Failed { reason } => Status::Broken {
            reason: reason.clone(),
            location: None,
        },
    }
}

fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("nothing")
}

/// Run `path arguments` and return what it printed on both streams.
fn run_report(
    path: &Path,
    arguments: &[&str],
    variables: &[(&str, String)],
    invocation: &str,
) -> Result<String, String> {
    let mut command = Command::new(path);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (name, value) in variables {
        command.env(name, value);
    }
    hide_console(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("could not start it: {}", ErrorChain(&error)))?;
    let stdout = read_all(child.stdout.take());
    let stderr = read_all(child.stderr.take());
    let status = wait_with_timeout(&mut child, invocation)?;
    let stdout = joined(stdout)?;
    let stderr = joined(stderr)?;
    if !status.success() {
        let said = if stderr.trim().is_empty() {
            &stdout
        } else {
            &stderr
        };
        return Err(format!(
            "`{invocation}` exited with {status}: {}",
            first_line(said)
        ));
    }
    Ok(format!("{stdout}\n{stderr}"))
}

fn wait_with_timeout(
    child: &mut std::process::Child,
    invocation: &str,
) -> Result<ExitStatus, String> {
    let deadline = Instant::now() + VERSION_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) => {
                if let Err(error) = child.kill().and_then(|()| child.wait().map(drop)) {
                    steelgum_platform::log::warn(format_args!(
                        "Could not stop `{invocation}` after it timed out: {}",
                        ErrorChain(&error)
                    ));
                }
                return Err(format!(
                    "`{invocation}` did not answer within {} seconds",
                    VERSION_TIMEOUT.as_secs()
                ));
            }
            Err(error) => {
                return Err(format!(
                    "could not wait for `{invocation}`: {}",
                    ErrorChain(&error)
                ));
            }
        }
    }
}

type Reader = Option<JoinHandle<io::Result<String>>>;

fn read_all(pipe: Option<impl Read + Send + 'static>) -> Reader {
    pipe.map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        })
    })
}

fn joined(reader: Reader) -> Result<String, String> {
    let Some(reader) = reader else {
        return Ok(String::new());
    };
    match reader.join() {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(error)) => Err(format!("could not read its output: {}", ErrorChain(&error))),
        Err(_) => Err("the thread reading its output stopped".to_owned()),
    }
}

/// Keep a console window from flashing up on Windows.
#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Other systems open no console for a child process.
#[cfg(not(windows))]
fn hide_console(_command: &mut Command) {}

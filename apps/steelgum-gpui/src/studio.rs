//! Isolated still renders of model assets, a few scene objects or material
//! swatches, for the `steelgum_render` MCP tool, and asset inspection for
//! `steelgum_inspect_asset`.
//!
//! The MCP server validates the request and resolves the subject from the
//! project, then starts this executable again with `--render-job JOB.json`.
//! That short-lived process renders offscreen with Bevy, without a window,
//! and writes one PNG per view. A separate process keeps GPU state and any
//! renderer failure out of the long-running MCP server.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use steelgum::job::{JobControl, spawn, wait};
use steelgum::kinds::{
    EngineKind, KindContext, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

pub(crate) mod animation;
pub(crate) mod camera;
pub(crate) mod inspect;
pub(crate) mod live;
mod posed;
mod posed_request;
#[cfg(any(target_os = "linux", windows))]
pub(crate) mod rebuild_skeleton;
#[cfg(any(target_os = "linux", windows))]
pub(crate) mod render;
pub(crate) mod request;
mod schema;
mod subject;

use camera::Bounds;
use request::{DEFAULT_BACKGROUND, DEFAULT_SIZE, Job, RenderArgs};
pub(crate) use schema::definition;

pub(crate) const TOOL: &str = "steelgum_render";
/// The hidden command line flag that runs one render job.
pub(crate) const JOB_FLAG: &str = "--render-job";
const JOB_FILE: &str = "render-job.json";
const RESULT_FILE: &str = "render-result.json";
const RENDER_TIMEOUT: Duration = Duration::from_secs(180);

/// What the render process reports back besides the images: the exchange
/// kind `steelgum.render-result`.
#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Outcome {
    kind: String,
    version: u32,
    /// The subject's world-space bounding box.
    bounds: Bounds,
}

impl EngineKind for Outcome {
    const ID: KindId = KindId::new("steelgum.render-result");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Render result";
    const DESCRIPTION: &'static str =
        "What the editor's render process measured for a render job besides the images.";
    const LOCATION: Location = Location::Exchange(
        "render-result.json in the capture folder, written by steelgum --render-job for the editor",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<steelgum::kinds::NamedFile> {
        Vec::new()
    }
}

/// Read an exchange file one Steelgum process wrote for another.
fn read_exchange<T: EngineKind>(path: &Path, what: &str) -> Result<T> {
    let bytes =
        std::fs::read(path).with_context(|| format!("Could not read {}", path.display()))?;
    crate::local_kinds::kind::<T>()?
        .read_exchange_text(&bytes)
        .map_err(|error| {
            anyhow::anyhow!("{} is not {what}: {}", path.display(), ErrorChain(&error))
        })
}

/// Validate a `steelgum_render` call, render it in a child process and list the images.
pub(crate) fn render(root: &Path, state: &Path, arguments: Value) -> Result<Value> {
    let directory = crate::editor::capture_directory(state, root)?;
    render_into(root, &directory, arguments)
}

/// Validate a `steelgum_render` request and render it into `directory`,
/// as the MCP tool does. The Asset Studio renders its thumbnails this way.
pub(crate) fn render_into(root: &Path, directory: &Path, arguments: Value) -> Result<Value> {
    let args: RenderArgs = serde_json::from_value(arguments)?;
    request::validate(&args)?;
    std::fs::create_dir_all(directory)
        .with_context(|| format!("Could not create {}", directory.display()))?;
    let directory = directory.to_owned();
    let (pieces, materials, view_bounds, posed_report) = if posed_request::is_posed(&args) {
        let posed = posed::resolve(root, &args, &directory)?;
        (posed.pieces, None, posed.view_bounds, Some(posed.report))
    } else {
        let (pieces, materials) = subject::subject(root, &args)?;
        (pieces, materials, Default::default(), None)
    };
    let job = Job {
        kind: Job::ID.as_str().to_owned(),
        version: Job::VERSION,
        root: root.to_owned(),
        directory: directory.clone(),
        pieces,
        materials,
        views: args.views,
        focus: args.focus,
        size: args.size.unwrap_or(DEFAULT_SIZE),
        background: args.background.unwrap_or(DEFAULT_BACKGROUND),
        show_bounds: args.show_bounds,
        view_bounds,
    };
    let job_path = directory.join(JOB_FILE);
    std::fs::write(&job_path, serde_json::to_vec_pretty(&job)?)?;
    let log = run_child(JOB_FLAG, &job_path, RENDER_TIMEOUT)?;
    let outcome: Outcome = read_exchange(&directory.join(RESULT_FILE), "a render result")?;
    let bounds = outcome.bounds;
    let captures: Vec<_> = job
        .views
        .iter()
        .map(|view| {
            let path = directory.join(format!("{}.png", view.name));
            let camera = crate::agent_activity::Camera::from(job.camera(view, &bounds));
            json!({
                "name": view.name,
                "png_path": path,
                "saved": path.is_file(),
                "camera": camera,
            })
        })
        .collect();
    let mut result = json!({
        "captures": captures,
        "directory": directory,
        "bounds": {
            "min": bounds.min,
            "max": bounds.max,
            "center": bounds.center(),
            "size": bounds.size(),
        },
        "log": crate::editor::tail(&log, 20),
    });
    if let Some(report) = posed_report {
        result["posed"] = report;
    }
    Ok(result)
}

/// The running Steelgum executable, to start again as the render process.
///
/// A rebuild replaces the file while the MCP server keeps running, so on
/// Linux `current_exe` then names a deleted path. `/proc/self/exe` still
/// opens the running image.
fn own_executable() -> Result<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        Ok(PathBuf::from("/proc/self/exe"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::current_exe().context("Could not find the Steelgum executable")
    }
}

/// Run a render process with `flag JOB` and return its log, stopping it
/// if it takes longer than `timeout`.
fn run_child(flag: &str, job: &Path, timeout: Duration) -> Result<String> {
    let mut command = std::process::Command::new(own_executable()?);
    command
        .arg(flag)
        .arg(job)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = spawn(&mut command).context("Could not start the renderer")?;
    let mut pipe = child.stderr.take().context("Renderer log unavailable")?;
    let reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let mut text = String::new();
        pipe.read_to_string(&mut text).map(|_| text)
    });
    let control = JobControl::default();
    let (finished, timer) = mpsc::channel::<()>();
    let watchdog = control.clone();
    std::thread::spawn(move || {
        if timer.recv_timeout(timeout) == Err(mpsc::RecvTimeoutError::Timeout) {
            watchdog.cancel();
        }
    });
    let status = wait(&mut child, &control)?;
    let _ = finished.send(());
    let log = reader
        .join()
        .map_err(|_| anyhow::anyhow!("Renderer log reader stopped"))??;
    match status {
        None => bail!(
            "The renderer took longer than {} s and was stopped\n{}",
            timeout.as_secs(),
            crate::editor::tail(&log, 40)
        ),
        Some(status) if !status.success() => {
            let failure = format!(
                "The renderer exited with {status}\n{}",
                crate::editor::tail(&log, 40)
            );
            // A GPU driver that cannot start a renderer is the usual cause;
            // name it with its install steps rather than the exit status alone.
            match crate::setup::renderer_problem() {
                Some(problem) => Err(anyhow::Error::new(problem).context(failure)),
                None => bail!("{failure}"),
            }
        }
        Some(_) => Ok(log),
    }
}

/// The render process: `steelgum --render-job JOB.json`.
pub(crate) fn run_job(arguments: &[OsString]) -> Result<()> {
    let [path] = arguments else {
        bail!("Usage: steelgum {JOB_FLAG} JOB.json");
    };
    let job: Job = read_exchange(Path::new(path), "a render job")?;
    render_job(&job)
}

#[cfg(any(target_os = "linux", windows))]
fn render_job(job: &Job) -> Result<()> {
    let rendered = render::render(job)?;
    for shot in &rendered.shots {
        let path = job.directory.join(format!("{}.png", shot.name));
        std::fs::write(&path, &shot.png)
            .with_context(|| format!("Could not write {}", path.display()))?;
    }
    let outcome = Outcome {
        kind: Outcome::ID.as_str().to_owned(),
        version: Outcome::VERSION,
        bounds: rendered.bounds,
    };
    std::fs::write(
        job.directory.join(RESULT_FILE),
        serde_json::to_vec_pretty(&outcome)?,
    )?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn render_job(_job: &Job) -> Result<()> {
    bail!("Isolated renders need the Bevy renderer, which this platform's build does not include")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The test binary stands in for Steelgum: starting it again must work
    /// however the running file was reached or replaced.
    #[test]
    fn starts_the_running_executable_again() {
        let status = std::process::Command::new(own_executable().unwrap())
            .arg("--list")
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }
}

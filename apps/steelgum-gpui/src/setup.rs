//! The desktop app's side of the dependency check: the GPU renderer probe,
//! the paths from Settings → Setup, and `steelgum --check-setup`.
//! `steelgum::dependencies` owns everything else.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use steelgum::dependencies::{
    self, Context, Environment, NeedsSetup, Overrides, RendererProbe, Report, RustPin,
};

use crate::settings::{Settings, SetupSettings};

pub(crate) const CLI_FLAG: &str = "--check-setup";
pub(crate) const CLI_USAGE: &str = "steelgum --check-setup [--json] [--project PATH]";

/// Check every dependency for a project in `folder`, or for Steelgum
/// itself. Starts a GPU renderer and runs each tool, so call it off the UI
/// thread.
pub(crate) fn check(overrides: &Overrides, folder: Option<&Path>) -> Result<Report> {
    Ok(dependencies::check_all(
        &context(overrides, folder)?,
        &probe_renderer(),
    ))
}

/// The context for checking or locating a dependency for a project in
/// `folder`. A feature about to run a tool passes it to
/// `steelgum::dependencies::locate` with the paths from
/// [`saved_overrides`], so a missing tool is reported with its install
/// steps.
pub(crate) fn context(overrides: &Overrides, folder: Option<&Path>) -> Result<Context> {
    let rust = match folder {
        Some(folder) => RustPin::for_folder(folder)?,
        None => RustPin::steelgum(),
    };
    Ok(Context {
        environment: Environment::current(),
        overrides: overrides.clone(),
        rust,
    })
}

/// The dependency context with the paths saved in Settings → Setup, for
/// features run from the command line, MCP or the editor.
pub(crate) fn saved_context() -> Result<Context> {
    context(&saved_overrides()?, None)
}

/// The paths set in Settings → Setup, read without moving an invalid file.
pub(crate) fn saved_overrides() -> Result<Overrides> {
    Ok(saved_setup()?.paths)
}

fn saved_setup() -> Result<SetupSettings> {
    Settings::setup(&Settings::path()?)
}

/// Start a renderer the way the editor does, to learn whether this
/// computer's GPU driver works.
#[cfg(any(target_os = "linux", windows))]
pub(crate) fn probe_renderer() -> RendererProbe {
    use steelgum_platform::error_chain::ErrorChain;

    // The editor draws with Vulkan on Linux and Direct3D 12 or Vulkan on Windows.
    let backends = if cfg!(windows) {
        wgpu::Backends::PRIMARY
    } else {
        wgpu::Backends::VULKAN
    };
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = match bevy::tasks::block_on(
        instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
    ) {
        Ok(adapter) => adapter,
        Err(error) => {
            return RendererProbe::Failed {
                reason: format!("no GPU adapter: {}", ErrorChain(&error)),
            };
        }
    };
    let info = adapter.get_info();
    if let Err(error) =
        bevy::tasks::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
    {
        return RendererProbe::Failed {
            reason: format!(
                "{} would not start a device: {}",
                info.name,
                ErrorChain(&error)
            ),
        };
    }
    RendererProbe::Started {
        adapter: format!("{} ({:?})", info.name, info.backend),
        driver: format!("{} {}", info.driver, info.driver_info)
            .trim()
            .to_owned(),
        software: info.device_type == wgpu::DeviceType::Cpu,
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn probe_renderer() -> RendererProbe {
    RendererProbe::Failed {
        reason: "Steelgum renders on Linux and Windows only".to_owned(),
    }
}

/// Why a render failed, when the GPU driver is the cause: the error then
/// names the driver and its install steps instead of a bare exit status.
pub(crate) fn renderer_problem() -> Option<NeedsSetup> {
    match probe_renderer() {
        RendererProbe::Started { .. } => None,
        RendererProbe::Failed { reason } => Some(dependencies::renderer_unavailable(&reason)),
    }
}

/// `steelgum --check-setup [--json] [--project PATH]`.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    let mut json = false;
    let mut project: Option<PathBuf> = None;
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--json") => json = true,
            Some("--project") => {
                project = Some(PathBuf::from(
                    arguments.next().context("--project needs a folder")?,
                ));
            }
            _ => bail!(
                "Usage: {CLI_USAGE}. {} is not an option",
                argument.display()
            ),
        }
    }
    let report = check(&saved_overrides()?, project.as_deref())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", report.text());
    }
    if !report.ready() {
        bail!(
            "A required dependency is missing or does not work. Install it with the steps above."
        );
    }
    Ok(())
}

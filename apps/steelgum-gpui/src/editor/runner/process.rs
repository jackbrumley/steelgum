use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

use anyhow::{Context as _, Result, bail};

use super::JobControl;

pub(super) fn build(
    manifest: &Path,
    binary: &str,
    checkout_toolchain: bool,
    release: bool,
    control: &JobControl,
) -> Result<Option<PathBuf>> {
    let built_with = Path::new(env!("CARGO"));
    let use_checkout_toolchain = checkout_toolchain && built_with.is_file();
    let cargo = if use_checkout_toolchain {
        built_with.as_os_str()
    } else {
        OsStr::new("cargo")
    };
    let mut command =
        steelgum::build::build_command(cargo).map_err(|error| anyhow::anyhow!("{error}"))?;
    command
        .current_dir(
            manifest
                .parent()
                .context("Cargo manifest has no parent folder")?,
        )
        .env_remove("RUSTUP_TOOLCHAIN")
        .arg("--manifest-path")
        .arg(manifest)
        .args(["--bin", binary, "--message-format=json", "--color=never"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if use_checkout_toolchain {
        let rustc = built_with.with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
        if rustc.is_file() {
            command.env("RUSTC", rustc);
        }
    }
    if release {
        command.arg("--release");
    }
    let mut child = spawn(&mut command)
        .context("Could not run Cargo. Install Rust and Cargo to build this project")?;
    let stdout = child.stdout.take().context("Cargo stdout unavailable")?;
    let stderr = child.stderr.take().context("Cargo stderr unavailable")?;
    let (status, artifact) = std::thread::scope(|scope| -> Result<_> {
        let messages = scope.spawn(|| read_build_messages(stdout, binary, control));
        let diagnostics = scope.spawn(|| read_diagnostics(stderr, control));
        let status = wait(&mut child, control)?;
        diagnostics
            .join()
            .map_err(|_| anyhow::anyhow!("Cargo log reader stopped"))??;
        let artifact = messages
            .join()
            .map_err(|_| anyhow::anyhow!("Cargo output reader stopped"))??;
        Ok((status, artifact))
    })?;
    match status {
        None => Ok(None),
        Some(status) if status.success() => artifact
            .map(Some)
            .context("Cargo did not report the built executable"),
        Some(status) => bail!("Cargo build exited with {status}\n{}", control.output()),
    }
}

pub(super) fn read_diagnostics(input: impl std::io::Read, control: &JobControl) -> Result<()> {
    for line in BufReader::new(input).lines() {
        let line = line?;
        eprintln!("{line}");
        control.record(line);
    }
    Ok(())
}

fn read_build_messages(
    input: impl std::io::Read,
    binary: &str,
    control: &JobControl,
) -> Result<Option<PathBuf>> {
    let mut executable = None;
    for line in BufReader::new(input).lines() {
        let line = line?;
        if !line.starts_with('{') {
            continue;
        }
        let message: serde_json::Value = serde_json::from_str(&line)?;
        match message["reason"].as_str() {
            Some("compiler-artifact") if message["target"]["name"] == binary => {
                if let Some(path) = message["executable"].as_str() {
                    executable = Some(PathBuf::from(path));
                }
            }
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    eprint!("{rendered}");
                    for line in rendered.lines().filter(|line| line.len() < 1000) {
                        control.record(line.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(executable)
}

pub(super) fn spawn(command: &mut Command) -> std::io::Result<Child> {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    command.spawn()
}

pub(super) fn wait(child: &mut Child, control: &JobControl) -> Result<Option<ExitStatus>> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if control.cancelled() {
            let pid = child.id();
            #[cfg(unix)]
            let stopped = Command::new("/bin/kill")
                .args(["-KILL", "--", &format!("-{pid}")])
                .status();
            #[cfg(windows)]
            let stopped = Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .status();
            #[cfg(not(any(unix, windows)))]
            let stopped: std::io::Result<ExitStatus> = Err(std::io::ErrorKind::Unsupported.into());
            if !stopped.is_ok_and(|status| status.success()) && child.try_wait()?.is_none() {
                child.kill()?;
            }
            child.wait()?;
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(75));
    }
}

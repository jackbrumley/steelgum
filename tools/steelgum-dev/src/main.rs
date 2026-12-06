use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, SystemTime};
use steelgum::check_exit::CheckExit;
use steelgum_platform::error_chain::ErrorChain;

mod clean;
mod land;
mod mint_uuid;
mod playtest;

const APP_NAME: &str = "steelgum-gpui";
const POLL_INTERVAL: Duration = Duration::from_millis(250);
const USAGE: &str = "Usage: cargo dev [--build-only | WORKTREE [SCENE_PATH_RELATIVE_TO_WORKTREE]]
       cargo dev --playtest WORKTREE ROUTE_PATH_RELATIVE_TO_WORKTREE [--release] [--trace-state]";

/// A command after `cargo dev`: its arguments and the usage text, returning
/// whether it succeeded.
type SubCommand = fn(&[OsString], &str) -> Result<bool, Box<dyn std::error::Error>>;
type Snapshot = BTreeMap<PathBuf, (SystemTime, u64)>;

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(error) => {
            steelgum_platform::log::error(ErrorChain(&*error));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut arguments = without_nested_alias(std::env::args_os().skip(1).collect());
    let usage = format!(
        "{USAGE}\n{}\n{}\n{}\n{}\n{}",
        verify_game::USAGE,
        land::USAGE,
        clean::USAGE,
        write_fixture::USAGE,
        mint_uuid::USAGE
    );
    // Writing a fixture and minting a UUID are not checks, so they keep
    // the plain exit codes.
    if arguments
        .first()
        .is_some_and(|first| first == "write-fixture")
    {
        write_fixture::run(&arguments[1..], &usage)?;
        return Ok(ExitCode::SUCCESS);
    }
    if arguments.first().is_some_and(|first| first == "mint-uuid") {
        mint_uuid::run(&arguments[1..], &usage)?;
        return Ok(ExitCode::SUCCESS);
    }
    let subcommand: Option<SubCommand> = match arguments.first() {
        Some(first) if first == "verify-game" => Some(verify_game::run),
        Some(first) if first == "land" => Some(land::run),
        Some(first) if first == "clean" => Some(clean::run),
        Some(first) if first == "--playtest" => Some(playtest::run),
        _ => None,
    };
    if let Some(subcommand) = subcommand {
        return Ok(check_exit(subcommand(&arguments[1..], &usage)));
    }
    let build_only = match arguments.as_mut_slice() {
        [] => false,
        [flag] if flag == "--build-only" => true,
        [flag] if flag == "--help" || flag == "-h" => {
            println!("{usage}");
            return Ok(ExitCode::SUCCESS);
        }
        [worktree] | [worktree, _] => {
            *worktree = std::path::absolute(Path::new(worktree))?.into_os_string();
            false
        }
        _ => return Err(usage.into()),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()?;
    let app = root.join("apps").join(APP_NAME);
    if build_only {
        if build(&app)?.is_none() {
            return Err("Steelgum desktop build failed".into());
        }
        println!("Steelgum desktop binary built and linked.");
        return Ok(ExitCode::SUCCESS);
    }
    let stopping = Arc::new(AtomicBool::new(false));
    ctrlc::set_handler({
        let stopping = Arc::clone(&stopping);
        move || stopping.store(true, Ordering::Relaxed)
    })?;
    watch(&root, &app, &arguments, &stopping)?;
    Ok(ExitCode::SUCCESS)
}

/// The `dev` alias in `.cargo/config.toml`, after `cargo`.
const ALIAS: [&str; 5] = ["run", "--locked", "-p", "steelgum-dev", "--"];

/// Cargo joins list values from every `.cargo/config.toml` above the working
/// directory, so in a worktree under `.claude/worktrees` the alias reaches
/// this binary with its own words repeated before the real arguments. Making
/// the alias a string would stop the join, but Cargo refuses to merge a
/// string with the list an older checkout still has, which would break every
/// Cargo command in older worktrees. Remove the repeats here instead.
fn without_nested_alias(mut arguments: Vec<OsString>) -> Vec<OsString> {
    while arguments.len() >= ALIAS.len()
        && arguments
            .iter()
            .zip(ALIAS)
            .all(|(argument, word)| argument == word)
    {
        arguments.drain(..ALIAS.len());
    }
    arguments
}

/// Exit a check with its [`CheckExit`] code: 0 passed, 1 failed, 2 could
/// not run, so a script tells a failure from a check that never ran.
fn check_exit(outcome: Result<bool, Box<dyn std::error::Error>>) -> ExitCode {
    let outcome = match outcome {
        Ok(passed) => CheckExit::ran(passed),
        Err(error) => {
            steelgum_platform::log::error(ErrorChain(&*error));
            CheckExit::CouldNotRun
        }
    };
    ExitCode::from(outcome.code())
}

fn watch(
    root: &Path,
    app: &Path,
    arguments: &[OsString],
    stopping: &AtomicBool,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(windows)]
    let launch_directory = tempfile::tempdir()?;
    let mut running = RunningApp::default();
    let mut previous = None;
    while !stopping.load(Ordering::Relaxed) {
        let current = snapshot(root, app)?;
        if previous.as_ref() != Some(&current) {
            println!("Building Steelgum…");
            let built = build(app)?;
            if stopping.load(Ordering::Relaxed) {
                break;
            }
            match built {
                Some(executable) if snapshot(root, app)? == current => {
                    running.stop()?;
                    #[cfg(windows)]
                    let executable = {
                        // Keep Cargo's executable writable while Steelgum runs.
                        let copy = launch_directory.path().join(format!("{APP_NAME}.exe"));
                        fs::copy(executable, &copy)?;
                        copy
                    };
                    println!("Starting Steelgum. Press Ctrl+C to stop watching.");
                    running.0 = Some(
                        Command::new(executable)
                            .args(arguments)
                            .current_dir(app)
                            .spawn()?,
                    );
                }
                Some(_) => {}
                None => println!("Build failed. Waiting for the next save."),
            }
            previous = Some(current);
        }
        thread::sleep(POLL_INTERVAL);
    }
    running.stop()?;
    Ok(())
}

fn snapshot(root: &Path, app: &Path) -> io::Result<Snapshot> {
    let core = root.join("crates/steelgum");
    let mut files = Snapshot::new();
    for path in [
        root.join("Cargo.toml"),
        app.join("Cargo.toml"),
        app.join("Cargo.lock"),
        app.join("rust-toolchain.toml"),
        app.join("build.rs"),
        core.join("Cargo.toml"),
        app.join("src"),
        core.join("src"),
    ] {
        collect_files(path, &mut files)?;
    }
    Ok(files)
}

fn collect_files(path: PathBuf, files: &mut Snapshot) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if metadata.is_dir() {
        for entry in fs::read_dir(&path)? {
            collect_files(entry?.path(), files)?;
        }
    } else {
        files.insert(path, (metadata.modified()?, metadata.len()));
    }
    Ok(())
}

fn build(app: &Path) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    let output = steelgum::build::build_command(std::ffi::OsStr::new("cargo"))?
        .current_dir(app)
        // Let the app's rust-toolchain.toml select its own toolchain.
        .env_remove("RUSTUP_TOOLCHAIN")
        .args(["--locked", "--bin", APP_NAME, "--message-format=json"])
        .stderr(Stdio::inherit())
        .output()?;
    let mut executable = None;
    for line in output.stdout.lines() {
        let line = line?;
        if !line.starts_with('{') {
            println!("{line}");
            continue;
        }
        let message: serde_json::Value = serde_json::from_str(&line)?;
        match message["reason"].as_str() {
            Some("compiler-message") => {
                if let Some(rendered) = message["message"]["rendered"].as_str() {
                    print_diagnostic(rendered);
                }
            }
            Some("compiler-artifact") if message["target"]["name"] == APP_NAME => {
                executable = message["executable"].as_str().map(PathBuf::from);
            }
            _ => {}
        }
    }
    if !output.status.success() {
        return Ok(None);
    }
    executable
        .map(Some)
        .ok_or_else(|| "Cargo built Steelgum but reported no executable".into())
}

fn print_diagnostic(rendered: &str) {
    if cfg!(target_os = "linux")
        && (rendered.contains("unable to find library -lxkbcommon-x11")
            || rendered.contains("cannot find -lxkbcommon-x11"))
    {
        eprintln!(
            "Steelgum could not link libxkbcommon-x11. Install the XKB X11 development package.\n\
             On Linux Mint, Ubuntu, or Debian: sudo apt install libxkbcommon-x11-dev"
        );
    } else {
        eprint!("{rendered}");
    }
}

#[derive(Default)]
struct RunningApp(Option<Child>);

impl RunningApp {
    fn stop(&mut self) -> io::Result<()> {
        if let Some(child) = self.0.as_mut() {
            if child.try_wait()?.is_none() {
                child.kill()?;
                child.wait()?;
            }
            self.0 = None;
        }
        Ok(())
    }
}

impl Drop for RunningApp {
    fn drop(&mut self) {
        if let Err(error) = self.stop() {
            eprintln!("Could not stop Steelgum: {}", ErrorChain(&error));
        }
    }
}

mod verify_game;
mod write_fixture;

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn removes_the_alias_a_nested_worktree_repeats() {
        let nested = args(&["run", "--locked", "-p", "steelgum-dev", "--", "land", "x"]);
        assert_eq!(without_nested_alias(nested), args(&["land", "x"]));
        let twice = [ALIAS.as_slice(), &ALIAS, &["--build-only"]].concat();
        assert_eq!(without_nested_alias(args(&twice)), args(&["--build-only"]));
    }

    #[test]
    fn keeps_ordinary_arguments() {
        for list in [
            &["--build-only"][..],
            &["run"],
            &["run", "--locked", "-p", "other", "--"],
            &[],
        ] {
            assert_eq!(without_nested_alias(args(list)), args(list));
        }
    }
}

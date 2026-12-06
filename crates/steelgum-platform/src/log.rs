//! Diagnostic logging for every Steelgum program: the editor, the MCP
//! server, game runners and command-line tools.
//!
//! A program calls [`init`] first thing in `main`. From then on each entry
//! goes to `logs/<program>.log` in the per-user state folder
//! ([`crate::user_folders::state`]) and to standard error, and a panic is
//! written to the log before the default panic hook prints it. Before
//! `init`, and in tests, entries go to standard error only.
//!
//! Several processes of one program append to the same file, so each line
//! names its process: `[2026-12-04T10:15:30.123Z] WARN [pid 4120]: message`.
//! Timestamps are UTC in RFC 3339 with milliseconds. A log larger than
//! [`ROTATE_BYTES`] when a program starts becomes `<program>.previous.log`.
//!
//! Standard output and standard error that are a command's own output, such
//! as JSON results, `--help` or telemetry packets, are not logging and do
//! not go through this module. `scripts/hygiene.py` (`diagnostic-output`)
//! lists the modules that may print.

use std::env;
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error_chain::ErrorChain;

/// A log past this size at start-up moves aside to `<program>.previous.log`.
pub const ROTATE_BYTES: u64 = 1 << 20;

/// The open log, set once by [`init`].
static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
        }
    }
}

/// A failure the program reports but survives.
pub fn error(message: impl Display) {
    record(Level::Error, &message.to_string());
}

/// Something went wrong and the program carried on with less.
pub fn warn(message: impl Display) {
    record(Level::Warn, &message.to_string());
}

/// A notable event, such as a reload.
pub fn info(message: impl Display) {
    record(Level::Info, &message.to_string());
}

/// Start logging to `logs/<program>.log`, install the panic hook and write
/// the session header. `program` is a file stem: ASCII letters, digits,
/// `-` and `_`. If the log cannot be opened, the reason is reported on
/// standard error and entries go there alone.
pub fn init(program: &str) {
    let path = match open(program) {
        Ok(path) => path,
        Err(problem) => {
            error(format_args!(
                "Steelgum logs to standard error only: {problem}"
            ));
            return;
        }
    };
    if LOG_FILE.set(path).is_err() {
        warn("Steelgum logging was started twice; the first log stays in use");
        return;
    }
    install_panic_hook();
    info(format_args!("SESSION START {}", session_header(program)));
}

fn open(program: &str) -> Result<PathBuf, String> {
    let valid = !program.is_empty()
        && program
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "-_".contains(character));
    if !valid {
        return Err(format!(
            "{program:?} is not a log name; use ASCII letters, digits, '-' and '_'"
        ));
    }
    let state = crate::user_folders::state()
        .map_err(|error| format!("no per-user state folder: {}", ErrorChain(&error)))?;
    let directory = state.join("logs");
    fs::create_dir_all(&directory).map_err(|error| {
        format!(
            "could not create {}: {}",
            directory.display(),
            ErrorChain(&error)
        )
    })?;
    let path = directory.join(format!("{program}.log"));
    rotate(&path, &directory.join(format!("{program}.previous.log")))?;
    Ok(path)
}

/// Move a large log aside. Another process of the same program may rotate
/// it at the same moment, so a log that has already gone is not an error.
fn rotate(path: &Path, previous: &Path) -> Result<(), String> {
    let size = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(format!(
                "could not read {}: {}",
                path.display(),
                ErrorChain(&error)
            ));
        }
    };
    if size <= ROTATE_BYTES {
        return Ok(());
    }
    match fs::rename(path, previous) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "could not move {} to {}: {}",
            path.display(),
            previous.display(),
            ErrorChain(&error)
        )),
    }
}

fn record(level: Level, message: &str) {
    let line = entry(SystemTime::now(), level, process::id(), message);
    if let Some(path) = LOG_FILE.get() {
        append_or_report(path, &line);
    }
    eprint!("{line}");
}

/// Append one whole line. Each entry is a single append, so lines from
/// several processes do not interleave within a line.
fn append_or_report(path: &Path, line: &str) {
    let written = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(line.as_bytes()));
    if let Err(error) = written {
        eprintln!(
            "Steelgum could not write its log {}: {}",
            path.display(),
            ErrorChain(&error)
        );
    }
}

/// Write each panic to the log, then let the default hook print it.
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        if let Some(path) = LOG_FILE.get() {
            let message = panic_message(panic);
            let line = entry(SystemTime::now(), Level::Error, process::id(), &message);
            append_or_report(path, &line);
        }
        default_hook(panic);
    }));
}

fn panic_message(panic: &PanicHookInfo<'_>) -> String {
    let thread = std::thread::current();
    let thread = thread.name().map_or_else(
        || "an unnamed thread".to_owned(),
        |name| format!("thread '{name}'"),
    );
    let payload = panic.payload();
    let text = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str));
    let text = text.unwrap_or("a panic without a text message");
    let location = panic.location().map_or_else(
        || "an unknown location".to_owned(),
        |location| location.to_string(),
    );
    format!("PANIC on {thread} at {location}: {text}")
}

/// One log line, ending in a newline. Continuation lines of a multi-line
/// message are indented so each entry starts with its timestamp.
fn entry(now: SystemTime, level: Level, pid: u32, message: &str) -> String {
    let message = message.trim_end().replace('\n', "\n    ");
    format!(
        "[{}] {} [pid {pid}]: {message}\n",
        timestamp(now),
        level.label()
    )
}

/// `now` as UTC RFC 3339 with milliseconds, the time format of every log
/// line. Records that name a time for people, such as `cargo dev land`'s
/// lock, use it too.
pub fn timestamp(now: SystemTime) -> String {
    match now.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => utc_rfc3339(elapsed.as_millis()),
        Err(error) => format!("clock before 1970 by {:?}", error.duration()),
    }
}

/// The UTC calendar date of `now`, written `YYYY-MM-DD`, for records that
/// keep a day, such as the date a file was imported.
pub fn utc_date(now: SystemTime) -> Result<String, std::time::SystemTimeError> {
    let millis = now.duration_since(UNIX_EPOCH)?.as_millis();
    let mut date = utc_rfc3339(millis);
    date.truncate("YYYY-MM-DD".len());
    Ok(date)
}

/// UTC RFC 3339 time for milliseconds since the Unix epoch, using Howard
/// Hinnant's `civil_from_days` so no time-zone dependency is needed.
fn utc_rfc3339(millis: u128) -> String {
    let seconds = millis / 1000;
    let second_of_day = seconds % 86_400;
    // Count days from 0000-03-01, so leap days fall at the end of each year.
    let shifted = seconds / 86_400 + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = if month_from_march < 10 {
        month_from_march + 3
    } else {
        month_from_march - 9
    };
    let year = era * 400 + year_of_era + u128::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        second_of_day / 3600,
        second_of_day % 3600 / 60,
        second_of_day % 60,
        millis % 1000
    )
}

/// Program, Steelgum version, build profile, platform, executable and
/// arguments, so a log says which run wrote it.
fn session_header(program: &str) -> String {
    let executable = match env::current_exe() {
        Ok(path) => path.display().to_string(),
        Err(error) => format!("unknown ({})", ErrorChain(&error)),
    };
    let arguments: Vec<String> = env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    format!(
        "{program}: Steelgum {} ({profile} build), {}, executable {executable}, arguments {arguments:?}",
        env!("CARGO_PKG_VERSION"),
        platform()
    )
}

#[cfg(target_os = "linux")]
fn platform() -> String {
    let variable = |name: &str| {
        env::var_os(name).map_or_else(
            || "unset".to_owned(),
            |value| value.to_string_lossy().into_owned(),
        )
    };
    let distribution = match fs::read_to_string("/etc/os-release") {
        Ok(text) => text
            .lines()
            .find_map(|line| line.strip_prefix("PRETTY_NAME="))
            .map_or_else(
                || "unknown (no PRETTY_NAME in /etc/os-release)".to_owned(),
                |name| name.trim_matches('"').to_owned(),
            ),
        Err(error) => format!("unknown (/etc/os-release: {})", ErrorChain(&error)),
    };
    format!(
        "linux {} ({distribution}), desktop {}, session {}",
        env::consts::ARCH,
        variable("XDG_CURRENT_DESKTOP"),
        variable("XDG_SESSION_TYPE")
    )
}

#[cfg(not(target_os = "linux"))]
fn platform() -> String {
    format!("{} {}", env::consts::OS, env::consts::ARCH)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn dates_are_the_utc_day() {
        let now = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        assert_eq!(utc_date(now).unwrap(), "2023-11-14");
    }

    #[test]
    fn timestamps_are_utc_rfc3339_with_milliseconds() {
        for (millis, expected) in [
            (0, "1970-01-01T00:00:00.000Z"),
            (951_782_400_000, "2000-02-29T00:00:00.000Z"),
            (1_700_000_000_123, "2023-11-14T22:13:20.123Z"),
            (4_102_444_799_999, "2099-12-31T23:59:59.999Z"),
        ] {
            assert_eq!(utc_rfc3339(millis), expected);
        }
    }

    #[test]
    fn entries_name_level_and_process_and_indent_continuations() {
        let now = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        assert_eq!(
            entry(now, Level::Warn, 42, "first\nsecond\n"),
            "[2023-11-14T22:13:20.123Z] WARN [pid 42]: first\n    second\n"
        );
    }

    #[test]
    fn rotation_moves_only_a_large_log() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("tool.log");
        let previous = folder.path().join("tool.previous.log");
        rotate(&path, &previous).map_err(io::Error::other)?;
        fs::write(&path, "small\n")?;
        rotate(&path, &previous).map_err(io::Error::other)?;
        assert!(path.is_file() && !previous.exists());
        let large = vec![b'x'; usize::try_from(ROTATE_BYTES).map_err(io::Error::other)? + 1];
        fs::write(&path, large)?;
        rotate(&path, &previous).map_err(io::Error::other)?;
        assert!(!path.exists() && previous.is_file());
        Ok(())
    }

    #[test]
    fn log_names_must_be_file_stems() {
        for name in ["", "../escape", "two words", "a/b"] {
            assert!(open(name).is_err(), "{name:?}");
        }
    }
}

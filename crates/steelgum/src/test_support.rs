//! Helpers that Steelgum's tests share across crates. This crate's own tests
//! use them directly; other crates enable the `test-support` feature from a
//! dev-dependency, so nothing here reaches a shipped build.
//!
//! [`write_executable`] is the only way a test makes a program it then runs.
//! The `test-executable-write` rule in `scripts/hygiene.py` forbids test
//! code from setting execute permission on a file any other way.

use std::path::{Path, PathBuf};

/// Why [`write_executable`] could not write a program.
#[derive(Debug, thiserror::Error)]
pub enum ExecutableError {
    #[cfg(unix)]
    #[error("could not start /bin/sh to write {}", path.display())]
    Start {
        path: PathBuf,
        source: std::io::Error,
    },
    #[cfg(unix)]
    #[error("could not send {} to /bin/sh", path.display())]
    Send {
        path: PathBuf,
        source: std::io::Error,
    },
    #[cfg(unix)]
    #[error("could not wait for /bin/sh to write {}", path.display())]
    Wait {
        path: PathBuf,
        source: std::io::Error,
    },
    #[cfg(unix)]
    #[error("/bin/sh could not write {}: {status}", path.display())]
    Shell {
        path: PathBuf,
        status: std::process::ExitStatus,
    },
    #[cfg(not(unix))]
    #[error("could not write {}", path.display())]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// Writes `text` to `path` as an executable script (mode 755 on Unix).
///
/// Tests run in parallel threads of one process. When a thread forks to run
/// a program while another thread holds a script open for writing, the child
/// inherits that writable handle, and running the script fails with "text
/// file busy" (ETXTBSY) until the child execs. A separate `sh` writes and
/// marks the file here, so the test process never holds a writable handle
/// to it.
#[cfg(unix)]
pub fn write_executable(path: &Path, text: &str) -> Result<(), ExecutableError> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let path_buf = || path.to_path_buf();
    let mut writer = Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "write-executable"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|source| ExecutableError::Start {
            path: path_buf(),
            source,
        })?;
    // `Stdio::piped()` above always gives the child an input pipe.
    let written = match writer.stdin.take() {
        Some(mut input) => input.write_all(text.as_bytes()),
        None => Err(std::io::Error::other(
            "/bin/sh started without a piped input",
        )),
    };
    // The pipe closed when `input` dropped, so `cat` has seen the end.
    let status = writer.wait().map_err(|source| ExecutableError::Wait {
        path: path_buf(),
        source,
    })?;
    // A shell that failed closes the pipe early, so its status explains a
    // failed send better than the broken pipe does.
    if !status.success() {
        return Err(ExecutableError::Shell {
            path: path_buf(),
            status,
        });
    }
    written.map_err(|source| ExecutableError::Send {
        path: path_buf(),
        source,
    })
}

/// Writes `text` to `path`. Windows has no execute bit and no ETXTBSY: a
/// file is runnable by its extension, and a plain write is enough.
#[cfg(not(unix))]
pub fn write_executable(path: &Path, text: &str) -> Result<(), ExecutableError> {
    std::fs::write(path, text).map_err(|source| ExecutableError::Write {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::write_executable;

    #[cfg(unix)]
    #[test]
    fn writes_a_script_that_runs() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().expect("a test folder");
        let path = folder.path().join("greet");
        write_executable(&path, "#!/bin/sh\necho \"hello $1\"\n").expect("the script");
        let mode = std::fs::metadata(&path)
            .expect("the script's metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
        let output = std::process::Command::new(&path)
            .arg("world")
            .output()
            .expect("the script runs");
        assert!(output.status.success());
        assert_eq!(output.stdout, b"hello world\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_missing_folder_is_an_error_naming_the_path() {
        let folder = tempfile::tempdir().expect("a test folder");
        let path = folder.path().join("missing").join("script");
        let error = write_executable(&path, "#!/bin/sh\n").expect_err("no folder to write into");
        assert!(error.to_string().contains("could not write"), "{error}");
        assert!(error.to_string().contains("missing"), "{error}");
    }

    #[test]
    fn writes_the_whole_text() {
        let folder = tempfile::tempdir().expect("a test folder");
        let path = folder.path().join("script");
        let text = format!("#!/bin/sh\n{}\n", "echo line\n".repeat(10_000));
        write_executable(&path, &text).expect("the script");
        assert_eq!(
            std::fs::read_to_string(&path).expect("the script's text"),
            text
        );
    }
}

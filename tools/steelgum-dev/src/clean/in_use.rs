//! Whether a running process uses a folder, so `cargo dev clean` and the
//! cleanup after a landing never remove a worktree or target folder from
//! under it.
//!
//! - Linux reads `/proc/PID/exe`, `cwd`, `fd/*` and `maps` of every process
//!   but this one: a process uses the folder when it runs a program from it,
//!   works in it, or has a file in it open or mapped. A process this user may
//!   not read, such as another user's or a kernel thread, is counted and
//!   reported in the line's reason, never guessed.
//! - Windows lists no process's files without native calls, so it renames
//!   the folder and back: Windows refuses while a process works in it or has
//!   a file in it open, but does not say which process.
//! - Other systems have no check yet, and every removal says so.

use std::fs;
use std::io;
use std::path::Path;

use steelgum_platform::error_chain::ErrorChain;

/// What the check found for one folder.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Keep it: the reason names the process using it, or why no check ran.
    Keep(String),
    /// Free to remove. The note says what the check could not see, if anything.
    Free(Option<String>),
}

/// Whether a running process uses `folder` or anything below it.
pub fn check(folder: &Path) -> Verdict {
    let folder = match fs::canonicalize(folder) {
        Ok(folder) => folder,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Verdict::Free(None),
        Err(error) => {
            return Verdict::Keep(format!(
                "could not resolve its path to check whether a process uses it: {}",
                ErrorChain(&error)
            ));
        }
    };
    platform_check(&folder)
}

/// `reason`, followed by the check's note when there is one.
pub fn with_note(reason: &str, note: Option<String>) -> String {
    match note {
        Some(note) => format!("{reason}; {note}"),
        None => reason.to_owned(),
    }
}

#[cfg(target_os = "linux")]
fn platform_check(folder: &Path) -> Verdict {
    match linux::survey(folder) {
        Ok(linux::Survey {
            user: Some(user), ..
        }) => Verdict::Keep(format!(
            "in use by pid {} ({}, {})",
            user.pid, user.name, user.hold
        )),
        Ok(linux::Survey {
            user: None,
            unreadable: 0,
        }) => Verdict::Free(None),
        Ok(linux::Survey {
            user: None,
            unreadable,
        }) => Verdict::Free(Some(format!(
            "{unreadable} process(es) of other users or the kernel could not be read, \
             so their use of it is unchecked"
        ))),
        Err(error) => Verdict::Keep(format!(
            "could not list processes to check whether one uses it: {}",
            ErrorChain(&error)
        )),
    }
}

#[cfg(windows)]
fn platform_check(folder: &Path) -> Verdict {
    let Some(name) = folder.file_name() else {
        return Verdict::Keep("a drive root is never removed".into());
    };
    let mut probe_name = name.to_os_string();
    probe_name.push(".steelgum-in-use-check");
    let probe = folder.with_file_name(probe_name);
    match fs::rename(folder, &probe) {
        Ok(()) => match fs::rename(&probe, folder) {
            Ok(()) => Verdict::Free(Some(
                "Windows does not name the processes using a folder, so this checked only \
                 that it could be moved"
                    .into(),
            )),
            Err(error) => Verdict::Keep(format!(
                "moved to {} to check whether a process uses it, and could not move it back: \
                 {}; move it back by hand",
                probe.display(),
                ErrorChain(&error)
            )),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Verdict::Free(None),
        Err(error) => Verdict::Keep(format!(
            "in use: Windows refused to move it ({}), so a process works in it or has a \
             file in it open",
            ErrorChain(&error)
        )),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn platform_check(_folder: &Path) -> Verdict {
    Verdict::Free(Some(
        "not checked for running processes: this system has no check yet".into(),
    ))
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    /// The first process found using the folder.
    pub struct User {
        pub pid: u32,
        pub name: String,
        /// How it uses the folder: `runs from here`, `has target/x open`.
        pub hold: String,
    }

    pub struct Survey {
        pub user: Option<User>,
        /// Processes whose files this user may not read.
        pub unreadable: usize,
    }

    /// What one process's `/proc` entry says about the folder.
    enum Holding {
        Holds(String),
        Clear,
        Unreadable,
    }

    pub fn survey(folder: &Path) -> io::Result<Survey> {
        let own = std::process::id();
        let mut unreadable = 0;
        for entry in fs::read_dir("/proc")? {
            let entry = entry?;
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == own {
                continue;
            }
            let process = entry.path();
            match holding(&process, folder) {
                Holding::Holds(hold) => {
                    return Ok(Survey {
                        user: Some(User {
                            pid,
                            name: name(&process),
                            hold,
                        }),
                        unreadable,
                    });
                }
                Holding::Clear => {}
                Holding::Unreadable => unreadable += 1,
            }
        }
        Ok(Survey {
            user: None,
            unreadable,
        })
    }

    /// The process's command name, from `/proc/PID/comm`.
    fn name(process: &Path) -> String {
        match fs::read_to_string(process.join("comm")) {
            Ok(text) => text.trim().to_owned(),
            Err(error) => format!("name unreadable: {}", error.kind()),
        }
    }

    /// Whether the process runs from, works in, or has a file open or mapped
    /// below `folder`. A link that is gone means the process ended or, for
    /// `exe`, is a kernel thread; any other failure makes it unreadable.
    fn holding(process: &Path, folder: &Path) -> Holding {
        let mut unreadable = false;
        let mut seen = |result: io::Result<PathBuf>| match result {
            Ok(path) => Some(path),
            Err(error) => {
                unreadable |= error.kind() != io::ErrorKind::NotFound;
                None
            }
        };
        if let Some(exe) = seen(fs::read_link(process.join("exe")))
            && exe.starts_with(folder)
        {
            return Holding::Holds("runs from here".into());
        }
        if let Some(cwd) = seen(fs::read_link(process.join("cwd")))
            && cwd.starts_with(folder)
        {
            return Holding::Holds("works in here".into());
        }
        match open_files(process) {
            Ok(files) => {
                if let Some(file) = files.iter().find(|file| file.starts_with(folder)) {
                    return Holding::Holds(format!("has {} open", inside(file, folder)));
                }
            }
            Err(error) => unreadable |= error.kind() != io::ErrorKind::NotFound,
        }
        match fs::read_to_string(process.join("maps")) {
            Ok(text) => {
                if let Some(file) = mapped_files(&text).find(|file| file.starts_with(folder)) {
                    return Holding::Holds(format!("has {} mapped", inside(file, folder)));
                }
            }
            Err(error) => unreadable |= error.kind() != io::ErrorKind::NotFound,
        }
        if unreadable {
            Holding::Unreadable
        } else {
            Holding::Clear
        }
    }

    /// Where each open file descriptor points. A descriptor closed while it
    /// is read is skipped.
    fn open_files(process: &Path) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for entry in fs::read_dir(process.join("fd"))? {
            match fs::read_link(entry?.path()) {
                Ok(file) => files.push(file),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(files)
    }

    /// The file paths in a `/proc/PID/maps` text. Each line holds an address
    /// range, permissions, offset, device and inode, then an optional path
    /// that may contain spaces.
    pub(super) fn mapped_files(maps: &str) -> impl Iterator<Item = &Path> {
        maps.lines().filter_map(|line| {
            let mut rest = line;
            for _ in 0..5 {
                rest = rest.trim_start().split_once(' ')?.1;
            }
            let path = rest.trim_start();
            path.starts_with('/').then(|| Path::new(path))
        })
    }

    /// `file` relative to `folder`, for a reason: `target/debug/x`, or `it`.
    fn inside(file: &Path, folder: &Path) -> String {
        match file.strip_prefix(folder) {
            Ok(relative) if relative.as_os_str().is_empty() => "it".into(),
            Ok(relative) => relative.display().to_string(),
            Err(_) => file.display().to_string(),
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) mod tests {
    use std::path::PathBuf;
    use std::process::{Child, Command};
    use std::time::{Duration, Instant};

    use super::*;

    /// A child process, killed and reaped when dropped, so a failed test
    /// leaves no process behind.
    pub struct Running(pub Child);

    impl Running {
        /// End the process and wait for it, so no zombie is left to read.
        pub fn end(mut self) {
            self.stop();
        }

        fn stop(&mut self) {
            let _ended = self.0.kill();
            let _reaped = self.0.wait();
        }
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop();
        }
    }

    fn folder(name: &str) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("steelgum-in-use-{name}-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        fs::create_dir_all(&root).unwrap();
        root
    }

    /// Check until the verdict keeps the folder, for a child still starting.
    fn kept(folder: &Path) -> String {
        let started = Instant::now();
        loop {
            match check(folder) {
                Verdict::Keep(reason) => return reason,
                free if started.elapsed() > Duration::from_secs(10) => {
                    panic!("{} stayed free: {free:?}", folder.display())
                }
                Verdict::Free(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }

    #[test]
    fn a_process_working_in_a_folder_keeps_it_until_it_ends() {
        let root = folder("cwd");
        let inner = root.join("target/debug");
        fs::create_dir_all(&inner).unwrap();
        let child = Running(
            Command::new("sleep")
                .arg("600")
                .current_dir(&inner)
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();
        let reason = kept(&root);
        assert_eq!(
            reason,
            format!("in use by pid {pid} (sleep, works in here)")
        );
        child.end();
        assert!(matches!(check(&root), Verdict::Free(_)));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_process_with_a_file_open_keeps_the_folder() {
        let root = folder("open");
        let held = root.join("held.txt");
        fs::write(&held, "held").unwrap();
        // The shell opens the file itself, so this process never holds a
        // descriptor that a child forked by another test could inherit. It
        // works outside the folder, so only the open file holds it.
        let child = Running(
            Command::new("sh")
                .args(["-c", "exec 3<\"$1\"; exec sleep 600", "sh"])
                .arg(&held)
                .current_dir(std::env::temp_dir())
                .spawn()
                .unwrap(),
        );
        let pid = child.0.id();
        let started = Instant::now();
        let reason = loop {
            let reason = kept(&root);
            if reason.contains("(sleep") || started.elapsed() > Duration::from_secs(10) {
                break reason;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(
            reason,
            format!("in use by pid {pid} (sleep, has held.txt open)")
        );
        child.end();
        assert!(matches!(check(&root), Verdict::Free(_)));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_missing_folder_is_free() {
        let gone = std::env::temp_dir().join("steelgum-in-use-never-created");
        assert_eq!(check(&gone), Verdict::Free(None));
    }

    #[test]
    fn reads_the_paths_of_mapped_files() {
        let maps = "\
5580a1c00000-5580a1c02000 r--p 00000000 103:02 1234   /home/a b/target/debug/game
7f0000000000-7f0000001000 rw-p 00000000 00:00 0
7ffd5e1f0000-7ffd5e211000 rw-p 00000000 00:00 0      [stack]
7f12a0000000-7f12a0100000 r-xp 00010000 103:02 99     /usr/lib/libc.so.6
";
        let files: Vec<&Path> = linux::mapped_files(maps).collect();
        assert_eq!(
            files,
            [
                Path::new("/home/a b/target/debug/game"),
                Path::new("/usr/lib/libc.so.6")
            ]
        );
    }
}

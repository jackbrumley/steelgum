//! A claim: which process wants or holds the landing lock, for which branch
//! and since when. The lock file and every queue ticket hold one.
//!
//! A claim is a small headed JSON document:
//!
//! ```json
//! {"kind": "steelgum.land-claim", "version": 1, "pid": 4120,
//!  "process_start": 912345, "branch": "agent/doors",
//!  "started": "2026-12-05T10:15:30.123Z"}
//! ```
//!
//! It is an exchange format (docs/data-formats.md): it lives only while its
//! process runs, so nothing migrates it. Processes from different Steelgum
//! revisions share the lock, so a claim of another kind or version is
//! reported as unreadable rather than guessed at.

use std::fs;
use std::io;
use std::path::Path;
use std::time::SystemTime;

use serde_json::{Value, json};
use steelgum_platform::error_chain::ErrorChain;

use super::flow::Failure;
use super::process;

pub const KIND: &str = "steelgum.land-claim";
pub const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    pub pid: u32,
    /// When the process started, in the platform's own units, where the
    /// platform reports it. It tells a live holder from a reused process ID.
    pub process_start: Option<u64>,
    pub branch: String,
    /// When the claim was made, as UTC RFC 3339.
    pub started: String,
}

impl Claim {
    /// A claim for this process.
    pub fn own(branch: &str) -> Result<Self, Failure> {
        let pid = std::process::id();
        Ok(Self {
            pid,
            process_start: process::start_of(pid)?,
            branch: branch.to_owned(),
            started: steelgum_platform::log::timestamp(SystemTime::now()),
        })
    }

    pub fn to_json(&self) -> String {
        json!({
            "kind": KIND,
            "version": VERSION,
            "pid": self.pid,
            "process_start": self.process_start,
            "branch": self.branch,
            "started": self.started,
        })
        .to_string()
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let value: Value = serde_json::from_str(text)
            .map_err(|error| format!("not JSON: {}", ErrorChain(&error)))?;
        let kind = value["kind"].as_str();
        let version = value["version"].as_u64();
        if kind != Some(KIND) || version != Some(VERSION) {
            return Err(format!(
                "kind {} version {}, not {KIND} version {VERSION}",
                value["kind"], value["version"]
            ));
        }
        let pid = value["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or("no process ID")?;
        let process_start = match &value["process_start"] {
            Value::Null => None,
            start => Some(
                start
                    .as_u64()
                    .ok_or("process_start is not a whole number")?,
            ),
        };
        let text_field = |name: &str| {
            value[name]
                .as_str()
                .map(str::to_owned)
                .ok_or(format!("no {name}"))
        };
        Ok(Self {
            pid,
            process_start,
            branch: text_field("branch")?,
            started: text_field("started")?,
        })
    }

    /// "pid 4120 (agent/doors, since 2026-12-05T10:15:30.123Z)"
    pub fn describe(&self) -> String {
        format!("pid {} ({}, since {})", self.pid, self.branch, self.started)
    }
}

/// What a claim file holds right now.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Missing,
    Claim(Claim),
    /// Not a claim this revision reads; `problem` says why, `text` is the content.
    Unreadable {
        problem: String,
        text: String,
    },
}

pub fn read(path: &Path) -> Result<Found, Failure> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Found::Missing),
        Err(error) => {
            return Err(
                format!("Could not read {}: {}", path.display(), ErrorChain(&error)).into(),
            );
        }
    };
    Ok(match Claim::parse(&text) {
        Ok(claim) => Found::Claim(claim),
        Err(problem) => Found::Unreadable { problem, text },
    })
}

/// Write `claim` to `path` only if nothing is there, all at once: readers
/// never see a half-written file. `false` when `path` already exists.
pub fn create(path: &Path, claim: &Claim) -> Result<bool, Failure> {
    let draft = path.with_extension(format!("draft-{}", claim.pid));
    fs::write(&draft, claim.to_json()).map_err(|error| {
        format!(
            "Could not write {}: {}",
            draft.display(),
            ErrorChain(&error)
        )
    })?;
    // A hard link fails when the target exists, so it creates the file with
    // its full content in one step on Linux and Windows alike.
    let linked = fs::hard_link(&draft, path);
    fs::remove_file(&draft).map_err(|error| {
        format!(
            "Could not remove {}: {}",
            draft.display(),
            ErrorChain(&error)
        )
    })?;
    match linked {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(format!(
            "Could not create {}: {}",
            path.display(),
            ErrorChain(&error)
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim() -> Claim {
        Claim {
            pid: 42,
            process_start: Some(7),
            branch: "agent/doors".into(),
            started: "2026-12-05T10:15:30.123Z".into(),
        }
    }

    #[test]
    fn round_trips_with_its_header() {
        let text = claim().to_json();
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["kind"], KIND);
        assert_eq!(value["version"], VERSION);
        assert_eq!(Claim::parse(&text), Ok(claim()));
        let unknown_start = Claim {
            process_start: None,
            ..claim()
        };
        assert_eq!(Claim::parse(&unknown_start.to_json()), Ok(unknown_start));
    }

    #[test]
    fn refuses_other_kinds_versions_and_the_bare_process_id() {
        let newer = claim().to_json().replace("\"version\":1", "\"version\":2");
        assert!(Claim::parse(&newer).unwrap_err().contains("version 2"));
        assert!(Claim::parse("4120\n").unwrap_err().contains("kind null"));
        assert!(
            Claim::parse("not json")
                .unwrap_err()
                .starts_with("not JSON")
        );
        let headless = r#"{"kind":"steelgum.land-claim","version":1,"branch":"x","started":"t"}"#;
        assert_eq!(Claim::parse(headless), Err("no process ID".into()));
    }

    #[test]
    fn creates_once_with_full_content() {
        let folder = std::env::temp_dir().join(format!("steelgum-claim-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("lock");
        assert_eq!(read(&path).unwrap(), Found::Missing);
        assert!(create(&path, &claim()).unwrap());
        let other = Claim { pid: 43, ..claim() };
        assert!(!create(&path, &other).unwrap());
        assert_eq!(read(&path).unwrap(), Found::Claim(claim()));
        let leftovers = fs::read_dir(&folder).unwrap().count();
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!(leftovers, 1, "drafts are removed");
    }
}

//! Local playtest records in Steelgum's state folder, never in Git.
//!
//! Each `.run` file holds a one-line JSON header and an optional PNG viewport
//! capture, published together. The newest five runs per route are kept.

use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{PlaytestError, RunResult, ensure};

const RUN_LIMIT: usize = 5;
const METADATA_LIMIT: u64 = 2 * 1024 * 1024;
const CAPTURE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Deserialize, Serialize)]
pub enum Capture {
    Saved { sha256: String },
    Unavailable(String),
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Record {
    /// Milliseconds since the Unix epoch.
    pub finished_at: i64,
    pub result: RunResult,
    pub capture: Capture,
}

#[derive(Debug)]
pub struct SavedRun {
    pub path: PathBuf,
    pub record: Record,
}

/// The current time in milliseconds since the Unix epoch, for `finished_at`.
pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

/// The history folder for one route of one worktree.
pub fn directory(state: &Path, worktree: &Path, route: &Path) -> PathBuf {
    let key = |path: &Path| format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()));
    state
        .join("playtest-runs-v1")
        .join(key(worktree))
        .join(key(route))
}

fn run_files(directory: &Path) -> Result<Vec<PathBuf>, PlaytestError> {
    let failed = PlaytestError::io("Could not open playtest history");
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failed(error)),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(PlaytestError::io("Could not open playtest history"))?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "run")
            && entry
                .file_type()
                .map_err(PlaytestError::io("Could not open playtest history"))?
                .is_file()
        {
            paths.push(path);
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths)
}

fn open_record(path: &Path) -> Result<(Record, BufReader<File>), PlaytestError> {
    let read_error = |source| PlaytestError::Read {
        path: path.to_owned(),
        source,
    };
    let mut reader = BufReader::new(File::open(path).map_err(read_error)?);
    let mut header = Vec::new();
    (&mut reader)
        .take(METADATA_LIMIT + 1)
        .read_until(b'\n', &mut header)
        .map_err(read_error)?;
    ensure(
        header.len() as u64 <= METADATA_LIMIT && header.last() == Some(&b'\n'),
        || format!("Invalid playtest history metadata in {}", path.display()),
    )?;
    let record = serde_json::from_slice(&header).map_err(|source| PlaytestError::Parse {
        path: path.to_owned(),
        source,
    })?;
    Ok((record, reader))
}

/// The newest saved runs first. A run removed while reading is skipped.
pub fn read_runs(directory: &Path) -> Result<Vec<SavedRun>, PlaytestError> {
    let mut runs = Vec::new();
    for path in run_files(directory)?.into_iter().take(RUN_LIMIT) {
        match open_record(&path) {
            Ok((record, _)) => runs.push(SavedRun { path, record }),
            Err(PlaytestError::Read { source, .. }) if source.kind() == io::ErrorKind::NotFound => {
            }
            Err(error) => return Err(error),
        }
    }
    Ok(runs)
}

/// Save a run with its viewport capture, or the reason there is none, and
/// trim the route's history to the newest five runs.
pub fn write_run(
    directory: &Path,
    result: &RunResult,
    finished_at: i64,
    png: &Result<Vec<u8>, String>,
) -> Result<PathBuf, PlaytestError> {
    let png = match png {
        Ok(bytes) if bytes.len() as u64 <= CAPTURE_LIMIT => Ok(bytes),
        Ok(_) => Err("The viewport capture exceeds 8 MiB".to_owned()),
        Err(error) => Err(error.clone()),
    };
    let capture = match &png {
        Ok(bytes) => Capture::Saved {
            sha256: format!("{:x}", Sha256::digest(bytes)),
        },
        Err(error) => Capture::Unavailable(error.clone()),
    };
    #[derive(Serialize)]
    struct Header<'a> {
        finished_at: i64,
        result: &'a RunResult,
        capture: Capture,
    }
    let header = serde_json::to_vec(&Header {
        finished_at,
        result,
        capture,
    })
    .map_err(PlaytestError::json("Could not encode the playtest record"))?;
    ensure((header.len() as u64) < METADATA_LIMIT, || {
        "The playtest history metadata exceeds 2 MiB".to_owned()
    })?;

    let failed = PlaytestError::io;
    let capture: &[u8] = match &png {
        Ok(bytes) => bytes,
        Err(_) => &[],
    };
    // Runs finished in the same millisecond take the next free sequence
    // number, so names still sort newest first.
    let mut sequence = 0_u32;
    let path = loop {
        let path = directory.join(format!("{finished_at:019}-{sequence:04}.run"));
        let contents = header.as_slice().chain(&b"\n"[..]).chain(capture);
        if crate::file_edit::create_local_state(&path, contents)
            .map_err(failed("Could not save the playtest record"))?
        {
            break path;
        }
        sequence = sequence.checked_add(1).ok_or_else(|| {
            PlaytestError::Invalid("Too many playtest records share one finish time".into())
        })?;
    };

    for previous in run_files(directory)?.into_iter().skip(RUN_LIMIT) {
        match fs::remove_file(previous) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(failed("Could not trim playtest history")(error)),
        }
    }
    Ok(path)
}

/// The PNG saved with a run, checked against its recorded fingerprint.
pub fn read_capture(path: &Path) -> Result<Vec<u8>, PlaytestError> {
    let (record, reader) = open_record(path)?;
    let Capture::Saved { sha256 } = record.capture else {
        return Err(PlaytestError::Invalid(
            "This playtest did not save a viewport capture".into(),
        ));
    };
    let mut bytes = Vec::new();
    reader
        .take(CAPTURE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|source| PlaytestError::Read {
            path: path.to_owned(),
            source,
        })?;
    ensure(
        bytes.len() as u64 <= CAPTURE_LIMIT && format!("{:x}", Sha256::digest(&bytes)) == sha256,
        || "The saved viewport capture is damaged".to_owned(),
    )?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn keeps_recent_runs_per_route_and_round_trips_capture() -> Result<(), PlaytestError> {
        let temp = tempfile::tempdir().unwrap();
        let directory = directory(temp.path(), Path::new("worktree"), Path::new("test"));
        let fixture = || -> RunResult {
            serde_json::from_str(
                r#"{
                    "route":"playtests/test.json","scene":"scene.json","passed":true,
                    "report":{"scene_sha256":"sha","ticks":5,"goal_reached":true,"events":[]},
                    "expected_event":true,"expected_trigger":"plate","expected_door":"door",
                    "inspect":"plate","inspect_scene":"scene.json"
                }"#,
            )
            .unwrap()
        };
        for index in 1..=7 {
            write_run(&directory, &fixture(), index, &Ok(vec![9]))?;
        }
        let saved = read_runs(&directory)?;
        assert_eq!(saved.len(), RUN_LIMIT);
        assert_eq!(run_files(&directory)?.len(), RUN_LIMIT);
        assert_eq!(saved[0].record.finished_at, 7);
        assert_eq!(saved[RUN_LIMIT - 1].record.finished_at, 3);
        assert_eq!(read_capture(&saved[0].path)?, [9]);
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&saved[0].path)
            .unwrap();
        file.write_all(&[1]).unwrap();
        assert!(read_capture(&saved[0].path).is_err());
        Ok(())
    }

    #[test]
    fn runs_finished_in_the_same_millisecond_keep_both() -> Result<(), PlaytestError> {
        let temp = tempfile::tempdir().unwrap();
        let result: RunResult = serde_json::from_str(
            r#"{
                "route":"playtests/test.json","scene":"scene.json","passed":true,
                "report":{"scene_sha256":"sha","ticks":5,"goal_reached":true,"events":[]},
                "expected_event":true,"expected_trigger":"plate","expected_door":"door",
                "inspect":"plate","inspect_scene":"scene.json"
            }"#,
        )
        .unwrap();
        let first = write_run(temp.path(), &result, 4, &Err("none".into()))?;
        let second = write_run(temp.path(), &result, 4, &Ok(vec![9]))?;
        assert_ne!(first, second);
        assert_eq!(run_files(temp.path())?, [second.clone(), first]);
        assert_eq!(read_capture(&second)?, [9]);
        Ok(())
    }
}

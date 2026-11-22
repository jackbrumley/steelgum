//! Local playtest records. Each file publishes a JSON header and its optional PNG together.

use std::fs::{self, File};
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::RunResult;

const RUN_LIMIT: usize = 5;
const METADATA_LIMIT: u64 = 2 * 1024 * 1024;
const CAPTURE_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
pub(super) enum Capture {
    Saved { sha256: String },
    Unavailable(String),
}

#[derive(Deserialize, Serialize)]
pub(super) struct Record {
    pub(super) finished_at: i64,
    pub(super) result: RunResult,
    pub(super) capture: Capture,
}

pub(super) struct SavedRun {
    pub(super) path: PathBuf,
    pub(super) record: Record,
}

pub(in crate::editor::runner) fn directory(state: &Path, worktree: &Path, route: &Path) -> PathBuf {
    let key = |path: &Path| format!("{:x}", Sha256::digest(path.as_os_str().as_encoded_bytes()));
    state
        .join("playtest-runs-v1")
        .join(key(worktree))
        .join(key(route))
}

fn run_files(directory: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).context("Could not open playtest history"),
    };
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "run") && entry.file_type()?.is_file() {
            paths.push(path);
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths)
}

fn open_record(path: &Path) -> Result<(Record, BufReader<File>)> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut header = Vec::new();
    (&mut reader)
        .take(METADATA_LIMIT + 1)
        .read_until(b'\n', &mut header)?;
    ensure!(
        header.len() as u64 <= METADATA_LIMIT && header.last() == Some(&b'\n'),
        "Invalid playtest history metadata in {}",
        path.display()
    );
    let record = serde_json::from_slice(&header)
        .with_context(|| format!("Could not read {}", path.display()))?;
    Ok((record, reader))
}

pub(super) fn read_runs(directory: &Path) -> Result<Vec<SavedRun>> {
    let mut runs = Vec::new();
    for path in run_files(directory)?.into_iter().take(RUN_LIMIT) {
        match open_record(&path) {
            Ok((record, _)) => runs.push(SavedRun { path, record }),
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(runs)
}

pub(in crate::editor::runner) fn write_run(
    directory: &Path,
    result: &RunResult,
    finished_at: i64,
    png: &Result<Vec<u8>, String>,
) -> Result<PathBuf> {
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
    })?;
    ensure!(
        (header.len() as u64) < METADATA_LIMIT,
        "The playtest history metadata exceeds 2 MiB"
    );

    fs::create_dir_all(directory).context("Could not create the playtest history folder")?;
    let mut temporary = tempfile::Builder::new()
        .prefix("pending-")
        .tempfile_in(directory)?;
    let suffix = temporary
        .path()
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .context("Invalid temporary file name")?;
    let path = directory.join(format!("{finished_at:019}-{suffix}.run"));
    temporary.write_all(&header)?;
    temporary.write_all(b"\n")?;
    if let Ok(bytes) = &png {
        temporary.write_all(bytes)?;
    }
    temporary.persist_noclobber(&path)?;

    for previous in run_files(directory)?.into_iter().skip(RUN_LIMIT) {
        match fs::remove_file(previous) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error).context("Could not trim playtest history"),
        }
    }
    Ok(path)
}

pub(super) fn read_capture(path: &Path) -> Result<Vec<u8>> {
    let (record, reader) = open_record(path)?;
    let Capture::Saved { sha256 } = record.capture else {
        anyhow::bail!("This playtest did not save a viewport capture");
    };
    let mut bytes = Vec::new();
    reader.take(CAPTURE_LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= CAPTURE_LIMIT && format!("{:x}", Sha256::digest(&bytes)) == sha256,
        "The saved viewport capture is damaged"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_recent_runs_per_route_and_round_trips_capture() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let directory = directory(temp.path(), Path::new("worktree"), Path::new("test"));
        let fixture = || -> Result<RunResult> {
            Ok(serde_json::from_str(
                r#"{
                    "route":"playtests/test.json","scene":"scene.json","passed":true,
                    "report":{"scene_sha256":"sha","ticks":5,"goal_reached":true,"events":[]},
                    "expected_event":true,"expected_trigger":"plate","expected_door":"door",
                    "inspect":"plate","inspect_scene":"scene.json"
                }"#,
            )?)
        };
        for index in 1..=7 {
            write_run(&directory, &fixture()?, index, &Ok(vec![9]))?;
        }
        let saved = read_runs(&directory)?;
        assert_eq!(saved.len(), RUN_LIMIT);
        assert_eq!(run_files(&directory)?.len(), RUN_LIMIT);
        assert_eq!(saved[0].record.finished_at, 7);
        assert_eq!(saved[RUN_LIMIT - 1].record.finished_at, 3);
        assert_eq!(read_capture(&saved[0].path)?, [9]);
        let mut file = fs::OpenOptions::new().append(true).open(&saved[0].path)?;
        file.write_all(&[1])?;
        assert!(read_capture(&saved[0].path).is_err());
        Ok(())
    }
}

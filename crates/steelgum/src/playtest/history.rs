//! Local playtest records in Steelgum's state folder, never in Git.
//!
//! Each `.run` file holds a one-line JSON header and an optional PNG viewport
//! capture, published together. The newest five runs per route are kept.
//!
//! The header line is the per-user kind `steelgum.playtest-run`. Version 1
//! stored neither `kind` nor `version`; version 2 carries both. Reading an
//! older run upgrades its header and writes the file back at once.

use crate::kinds::TextLayout;
use std::fs::{self, File};
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use super::{PlaytestError, RunResult, ensure};
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, Problem, Scope, Unheaded, engine_kind,
    per_user,
};

const RUN_LIMIT: usize = 5;
const METADATA_LIMIT: u64 = 2 * 1024 * 1024;
const CAPTURE_LIMIT: u64 = 8 * 1024 * 1024;

/// The viewport capture saved after the header line, or why there is none.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
pub enum Capture {
    Saved { sha256: String },
    Unavailable(String),
}

/// The header line of a saved run.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    kind: String,
    version: u32,
    /// Milliseconds since the Unix epoch.
    pub finished_at: i64,
    pub result: RunResult,
    pub capture: Capture,
}

impl EngineKind for Record {
    const ID: KindId = KindId::new("steelgum.playtest-run");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Playtest run";
    const DESCRIPTION: &'static str = "The first line of a saved playtest run in the editor's history: when it finished, its evaluated result and its viewport capture.";
    const LOCATION: Location =
        Location::UserState("Steelgum's state folder, playtest-runs-v1/<worktree>/<route>/*.run");
    const SCOPE: Scope = Scope::PerUser;
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        // Version 2 adds the header and the optional `inspect_uuid`.
        vec![Migration {
            from: 1,
            upgrade: |_, _| Ok(()),
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// A run record is per-user state and names no project file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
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

/// Read a run's header line, upgrading an older one and writing the file
/// back. The reader returned holds what follows the header: the capture.
fn open_record(path: &Path) -> Result<(Record, Box<dyn io::Read>), PlaytestError> {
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
    let value: serde_json::Value =
        crate::json_text::parse_value(&header).map_err(|source| PlaytestError::Parse {
            path: path.to_owned(),
            source,
        })?;
    let kind = engine_kind::<Record>()?;
    let older = kind
        .stored_version(&value)
        .is_ok_and(|stored| stored < kind.version());
    // An older run is read whole before it is replaced, so no handle stays
    // open on the file while the upgraded run is written back.
    let mut capture = Vec::new();
    if older {
        (&mut reader)
            .take(CAPTURE_LIMIT + 1)
            .read_to_end(&mut capture)
            .map_err(read_error)?;
    }
    let loaded = per_user::load(kind, path, value, |record: &Record| {
        let mut bytes = serde_json::to_vec(record)?;
        bytes.push(b'\n');
        bytes.extend_from_slice(&capture);
        Ok(bytes)
    })
    .map_err(|source| PlaytestError::History(Box::new(source)))?;
    let rest: Box<dyn io::Read> = if older {
        Box::new(io::Cursor::new(capture))
    } else {
        Box::new(reader)
    };
    Ok((loaded.document, rest))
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
        kind: &'static str,
        version: u32,
        finished_at: i64,
        result: &'a RunResult,
        capture: Capture,
    }
    let header = serde_json::to_vec(&Header {
        kind: Record::ID.as_str(),
        version: Record::VERSION,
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

    #[test]
    fn a_version_one_run_is_upgraded_and_written_back_with_its_capture() -> Result<(), PlaytestError>
    {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("0000000000000000004-0000.run");
        let capture = [7_u8, 8, 9];
        let header = format!(
            r#"{{"finished_at":4,"result":{{"route":"playtests/test.json","scene":"scene.json","passed":true,"report":{{"scene_sha256":"sha","ticks":5,"goal_reached":true,"events":[]}},"expected_event":true,"expected_trigger":"plate","expected_door":"door","inspect":"plate","inspect_scene":"scene.json"}},"capture":{{"Saved":{{"sha256":"{:x}"}}}}}}"#,
            Sha256::digest(capture)
        );
        let mut bytes = header.into_bytes();
        bytes.push(b'\n');
        bytes.extend_from_slice(&capture);
        fs::write(&path, &bytes).unwrap();

        assert_eq!(read_capture(&path)?, capture);
        let saved = fs::read(&path).unwrap();
        let line = saved.split(|byte| *byte == b'\n').next().unwrap();
        let header: serde_json::Value = serde_json::from_slice(line).unwrap();
        assert_eq!(header["kind"], Record::ID.as_str());
        assert_eq!(header["version"], Record::VERSION);
        assert!(saved.ends_with(&capture));
        let runs = read_runs(temp.path())?;
        assert_eq!(runs[0].record.finished_at, 4);
        Ok(())
    }
}

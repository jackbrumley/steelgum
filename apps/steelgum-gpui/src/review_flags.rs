//! Review flags saved per worktree, so agents can read what a person flagged.
//!
//! The editor records a flag when someone flags an object for review. The MCP
//! server lists and resolves the same flags without a running window. Flags are
//! local tool state, kept outside the project so they never enter Git.

use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

const DIRECTORY: &str = "review-flags-v1";
const STORE_VERSION: u32 = 1;
const MAX_STORE_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_RESOLUTION_CHARS: usize = 512;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Flag {
    pub(crate) id: String,
    pub(crate) created: String,
    pub(crate) scene: PathBuf,
    pub(crate) object_id: String,
    pub(crate) note: String,
    pub(crate) revision: String,
    pub(crate) request: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) screenshot: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resolution: Option<Resolution>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Resolution {
    pub(crate) resolved: String,
    pub(crate) note: String,
}

/// The fields a person supplies when flagging an object.
pub(crate) struct NewFlag {
    pub(crate) scene: PathBuf,
    pub(crate) object_id: String,
    pub(crate) note: String,
    pub(crate) revision: &'static str,
    pub(crate) request: String,
    pub(crate) screenshot: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Store {
    version: u32,
    next: u64,
    worktree: PathBuf,
    flags: Vec<Flag>,
}

/// Save a new open flag and return its stable ID.
pub(crate) fn record(state: &Path, worktree: &Path, flag: NewFlag) -> Result<String> {
    update(state, worktree, |store| {
        store.next += 1;
        let id = format!("flag-{}", store.next);
        store.flags.push(Flag {
            id: id.clone(),
            created: now(),
            scene: flag.scene,
            object_id: flag.object_id,
            note: flag.note,
            revision: flag.revision.to_owned(),
            request: flag.request,
            screenshot: flag.screenshot,
            resolution: None,
        });
        Ok(id)
    })
}

pub(crate) fn list(state: &Path, worktree: &Path) -> Result<Vec<Flag>> {
    let path = store_path(state, worktree)?;
    Ok(read(&path, worktree)?.flags)
}

/// Mark an open flag as handled, with a short account of what changed.
pub(crate) fn resolve(state: &Path, worktree: &Path, id: &str, note: &str) -> Result<Flag> {
    let note = note.trim();
    ensure!(!note.is_empty(), "Describe how the flag was resolved");
    ensure!(
        note.chars().count() <= MAX_RESOLUTION_CHARS,
        "Keep the resolution under {MAX_RESOLUTION_CHARS} characters"
    );
    update(state, worktree, |store| {
        let Some(flag) = store.flags.iter_mut().find(|flag| flag.id == id) else {
            bail!("No review flag {id:?} exists for this worktree");
        };
        ensure!(
            flag.resolution.is_none(),
            "Review flag {id:?} is already resolved"
        );
        flag.resolution = Some(Resolution {
            resolved: now(),
            note: note.to_owned(),
        });
        Ok(flag.clone())
    })
}

fn update<T>(
    state: &Path,
    worktree: &Path,
    change: impl FnOnce(&mut Store) -> Result<T>,
) -> Result<T> {
    let path = store_path(state, worktree)?;
    let directory = path.parent().context("Review flag store has no folder")?;
    fs::create_dir_all(directory)
        .with_context(|| format!("Could not create {}", directory.display()))?;
    // The editor and MCP server are separate processes that both write flags.
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("lock"))
        .context("Could not open the review flag lock")?;
    lock.lock()
        .context("Could not lock the review flag store")?;
    let mut store = read(&path, worktree)?;
    let result = change(&mut store)?;
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(file.as_file_mut(), &store)?;
    file.write_all(b"\n")?;
    file.persist(&path)
        .map_err(|error| error.error)
        .with_context(|| format!("Could not save {}", path.display()))?;
    Ok(result)
}

fn read(path: &Path, worktree: &Path) -> Result<Store> {
    let bytes = match File::open(path) {
        Ok(file) => {
            use std::io::Read as _;
            let mut bytes = Vec::new();
            file.take(MAX_STORE_BYTES + 1).read_to_end(&mut bytes)?;
            ensure!(
                bytes.len() as u64 <= MAX_STORE_BYTES,
                "{} exceeds the review flag size limit",
                path.display()
            );
            bytes
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Store {
                version: STORE_VERSION,
                worktree: worktree.to_owned(),
                ..Store::default()
            });
        }
        Err(error) => {
            return Err(error).with_context(|| format!("Could not read {}", path.display()));
        }
    };
    let store: Store = serde_json::from_slice(&bytes)
        .with_context(|| format!("Could not decode {}", path.display()))?;
    ensure!(
        store.version == STORE_VERSION,
        "{} uses unsupported review flag version {}",
        path.display(),
        store.version
    );
    ensure!(
        store.worktree == worktree,
        "{} belongs to {}, not {}",
        path.display(),
        store.worktree.display(),
        worktree.display()
    );
    Ok(store)
}

fn store_path(state: &Path, worktree: &Path) -> Result<PathBuf> {
    ensure!(
        worktree.is_absolute(),
        "Review flags need an absolute worktree path"
    );
    let key = format!(
        "{:x}",
        Sha256::digest(worktree.as_os_str().as_encoded_bytes())
    );
    Ok(state.join(DIRECTORY).join(format!("{key}.json")))
}

fn now() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(object: &str) -> NewFlag {
        NewFlag {
            scene: PathBuf::from("scenes/ground.json"),
            object_id: object.to_owned(),
            note: "Door is too low".to_owned(),
            revision: "after",
            request: "Review Door in Steelgum.".to_owned(),
            screenshot: None,
        }
    }

    #[test]
    fn records_lists_and_resolves_flags_per_worktree() -> Result<()> {
        let state = tempfile::tempdir()?;
        let first = state.path().join("game");
        let second = state.path().join("other");

        assert_eq!(record(state.path(), &first, sample("door"))?, "flag-1");
        assert_eq!(record(state.path(), &first, sample("wall"))?, "flag-2");
        assert_eq!(record(state.path(), &second, sample("door"))?, "flag-1");

        let resolved = resolve(state.path(), &first, "flag-1", "Raised the door by 0.5 m")?;
        assert_eq!(
            resolved.resolution.unwrap().note,
            "Raised the door by 0.5 m"
        );

        let flags = list(state.path(), &first)?;
        assert_eq!(flags.len(), 2);
        assert!(flags[0].resolution.is_some());
        assert!(flags[1].resolution.is_none());
        assert_eq!(list(state.path(), &second)?.len(), 1);
        Ok(())
    }

    #[test]
    fn rejects_unknown_repeated_and_empty_resolutions() -> Result<()> {
        let state = tempfile::tempdir()?;
        let worktree = state.path().join("game");
        record(state.path(), &worktree, sample("door"))?;

        assert!(resolve(state.path(), &worktree, "flag-9", "Done").is_err());
        assert!(resolve(state.path(), &worktree, "flag-1", "  ").is_err());
        resolve(state.path(), &worktree, "flag-1", "Done")?;
        assert!(resolve(state.path(), &worktree, "flag-1", "Again").is_err());
        Ok(())
    }

    #[test]
    fn an_empty_worktree_has_no_flags() -> Result<()> {
        let state = tempfile::tempdir()?;
        assert!(list(state.path(), &state.path().join("game"))?.is_empty());
        Ok(())
    }
}

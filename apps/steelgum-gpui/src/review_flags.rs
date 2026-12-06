//! Review flags saved per worktree, so agents can read what a person flagged.
//!
//! The editor records a flag when someone flags an object for review. The MCP
//! server lists and resolves the same flags without a running window. Flags are
//! local tool state, kept outside the project so they never enter Git.
//!
//! Each worktree's store is the per-user kind `steelgum.review-flags`.
//! Version 1 stored `version` without `kind`; version 2 carries the full
//! header and the flagged object's UUID beside its label. Reading an older
//! store upgrades it and writes it back.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use steelgum::kinds::TextLayout;

use anyhow::{Context as _, Result, bail, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use steelgum::identity::Uuid;
use steelgum::kinds::per_user;
use steelgum::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, Problem, Scope, Unheaded,
};

/// The folder keeps the name of the first store layout; the header now
/// carries the version.
const DIRECTORY: &str = "review-flags-v1";
const MAX_STORE_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_RESOLUTION_CHARS: usize = 512;

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Flag {
    pub(crate) id: String,
    pub(crate) created: String,
    pub(crate) scene: PathBuf,
    /// The flagged object's label.
    pub(crate) object_id: String,
    /// The flagged object's UUID, beside its label, once scenes give their
    /// objects UUIDs (step F1 of `docs/data-formats.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) object_uuid: Option<Uuid>,
    pub(crate) note: String,
    pub(crate) revision: String,
    pub(crate) request: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) screenshot: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resolution: Option<Resolution>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Resolution {
    pub(crate) resolved: String,
    pub(crate) note: String,
}

/// The fields a person supplies when flagging an object.
pub(crate) struct NewFlag {
    pub(crate) scene: PathBuf,
    pub(crate) object_id: String,
    /// The object's UUID in the scene the flag was raised on.
    pub(crate) object_uuid: Option<Uuid>,
    pub(crate) note: String,
    pub(crate) revision: &'static str,
    pub(crate) request: String,
    pub(crate) screenshot: Option<PathBuf>,
}

/// One worktree's flags.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Store {
    kind: String,
    version: u32,
    /// The number of the last flag created, for the next flag's ID.
    next: u64,
    worktree: PathBuf,
    flags: Vec<Flag>,
}

impl EngineKind for Store {
    const ID: KindId = KindId::new("steelgum.review-flags");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Review flags";
    const DESCRIPTION: &'static str =
        "The objects a person flagged for review in one worktree, and how agents resolved them.";
    const LOCATION: Location =
        Location::UserState("Steelgum's state folder, review-flags-v1/<worktree>.json");
    const SCOPE: Scope = Scope::PerUser;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        // Version 2 adds the header and the optional `object_uuid`.
        vec![Migration {
            from: 1,
            upgrade: |_, _| Ok(()),
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// Per-user state names no project file.
    fn named_files(&self) -> Vec<steelgum::kinds::NamedFile> {
        Vec::new()
    }
}

impl Store {
    fn empty(worktree: &Path) -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            next: 0,
            worktree: worktree.to_owned(),
            flags: Vec::new(),
        }
    }

    fn encode(&self) -> serde_json::Result<Vec<u8>> {
        let mut text = serde_json::to_vec_pretty(self)?;
        text.push(b'\n');
        Ok(text)
    }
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
            object_uuid: flag.object_uuid,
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
    locked(state, worktree, |path| Ok(read(path, worktree)?.flags))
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
    locked(state, worktree, |path| {
        let mut store = read(path, worktree)?;
        let result = change(&mut store)?;
        steelgum::file_edit::replace_local_state(path, &store.encode()?)
            .with_context(|| format!("Could not save {}", path.display()))?;
        Ok(result)
    })
}

/// Run `body` on the store's path while holding its lock. Readers lock it
/// too, because reading an older store writes it back upgraded.
fn locked<T>(state: &Path, worktree: &Path, body: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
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
    body(&path)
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
            return Ok(Store::empty(worktree));
        }
        Err(error) => {
            return Err(error).with_context(|| format!("Could not read {}", path.display()));
        }
    };
    let value = serde_json::from_slice(&bytes)
        .with_context(|| format!("Could not decode {}", path.display()))?;
    let kind = crate::local_kinds::kind::<Store>()?;
    let store = per_user::load(kind, path, value, Store::encode)?.document;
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
            object_uuid: None,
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
    fn a_version_one_store_is_upgraded_and_written_back() -> Result<()> {
        let state = tempfile::tempdir()?;
        let worktree = state.path().join("game");
        let path = store_path(state.path(), &worktree)?;
        fs::create_dir_all(path.parent().unwrap())?;
        let flag = serde_json::json!({
            "id": "flag-1", "created": "2026-12-04T10:00:00+11:00",
            "scene": "scenes/ground.json", "object_id": "door", "note": "Too low",
            "revision": "after", "request": "Review Door"
        });
        let old =
            serde_json::json!({"version": 1, "next": 1, "worktree": worktree, "flags": [flag]});
        fs::write(&path, serde_json::to_vec(&old)?)?;
        let flags = list(state.path(), &worktree)?;
        assert_eq!(flags[0].object_id, "door");
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        assert_eq!(saved["kind"], Store::ID.as_str());
        assert_eq!(saved["version"], Store::VERSION);
        Ok(())
    }

    #[test]
    fn an_empty_worktree_has_no_flags() -> Result<()> {
        let state = tempfile::tempdir()?;
        assert!(list(state.path(), &state.path().join("game"))?.is_empty());
        Ok(())
    }
}

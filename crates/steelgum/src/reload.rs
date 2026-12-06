//! Watching a project's data so a running game can apply edits live.
//!
//! [`ProjectWatcher`] follows the documents of registered kinds that the
//! project lists, such as `materials.json`, and the scenes a game says it
//! shows. When a file's content changes, the watcher loads it with the same
//! validation tools use and reports the new data, or why it was rejected.
//! A game keeps its last valid data when a change is rejected.
//!
//! The watcher is the one owner of noticing that project files changed. A
//! game calls [`ProjectWatcher::poll`] for checked data. The editor, which
//! reloads through its own project operations, calls
//! [`ProjectWatcher::changes`] for the changed paths alone.
//!
//! The watcher reads files only when its owner polls, so the owner picks the
//! rate and a test can drive it step by step. Content is compared by SHA-256,
//! so saving identical bytes reports nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::kinds::KindContext;
use crate::materials::{MaterialLibrary, check_references};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use crate::{Scene, SceneError};
use steelgum_platform::error_chain::ErrorChain;

/// What changed on disk since the last poll.
#[derive(Debug)]
pub enum Reload {
    /// A document of a registered kind at its current version, checked.
    Document {
        path: PathBuf,
        kind: String,
        value: Value,
    },
    /// A watched scene that loads and whose materials and typed properties check.
    Scene { path: PathBuf, scene: Scene },
    /// A change the game must not apply, with the reason to show the author.
    Rejected { path: PathBuf, reason: String },
}

/// What the last poll found in a file: nothing, a content fingerprint, or a read error.
#[derive(Clone, Debug, PartialEq)]
enum Seen {
    Missing,
    Content(String),
    Unreadable(String),
}

impl Seen {
    fn of(read: &Result<Option<Vec<u8>>, String>) -> Self {
        match read {
            Ok(Some(bytes)) => Self::Content(crate::playtest::fingerprint(bytes)),
            Ok(None) => Self::Missing,
            Err(reason) => Self::Unreadable(reason.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// `steelgum.json` itself. [`ProjectWatcher::poll`] applies it through
    /// the documents it lists; [`ProjectWatcher::changes`] reports its edits.
    Manifest,
    Document(String),
    Scene,
}

/// A followed file whose content differs from the last poll.
struct Change {
    path: PathBuf,
    source: Source,
    read: Result<Option<Vec<u8>>, String>,
    was_present: bool,
}

/// Follows a project's manifest, its registered documents and the scenes a game shows.
pub struct ProjectWatcher {
    root: PathBuf,
    files: BTreeMap<PathBuf, (Source, Seen)>,
    /// The last manifest problem reported, so a broken manifest is reported once.
    manifest_error: Option<String>,
}

impl ProjectWatcher {
    /// Start following the project's manifest and registered documents as
    /// they are now. A missing or broken manifest does not stop the watcher:
    /// [`Self::poll`] reports it once and follows the documents once it reads.
    pub fn new(root: &Path) -> Self {
        let mut watcher = Self {
            root: root.to_owned(),
            files: BTreeMap::new(),
            manifest_error: None,
        };
        let manifest = PathBuf::from(MANIFEST_FILE);
        let seen = Seen::of(&watcher.read(&manifest));
        watcher.files.insert(manifest, (Source::Manifest, seen));
        // A manifest that does not read leaves `manifest_error` empty, so the
        // first poll reports it.
        if let Ok(listed) = crate::documents::registered(root) {
            for (path, kind) in listed {
                let seen = Seen::of(&watcher.read(&path));
                watcher.files.insert(path, (Source::Document(kind), seen));
            }
        }
        watcher
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Follow a scene from its current content, so only later edits report.
    pub fn watch_scene(&mut self, path: &Path) {
        let seen = Seen::of(&self.read(path));
        self.files.insert(path.to_owned(), (Source::Scene, seen));
    }

    pub fn unwatch_scene(&mut self, path: &Path) {
        if self
            .files
            .get(path)
            .is_some_and(|(source, _)| *source == Source::Scene)
        {
            self.files.remove(path);
        }
    }

    /// Read every followed file and report what changed since the last poll,
    /// loaded and checked.
    pub fn poll(&mut self) -> Vec<Reload> {
        let (manifest_issue, changes) = self.detect();
        let mut reloads: Vec<Reload> = manifest_issue.into_iter().collect();
        for Change {
            path,
            source,
            read,
            was_present,
        } in changes
        {
            // The documents the manifest lists carry its data to a game.
            if source == Source::Manifest {
                continue;
            }
            let reload = match read {
                Ok(Some(bytes)) => self.load(&path, &source, bytes),
                Err(reason) => Reload::Rejected { path, reason },
                Ok(None) if was_present => Reload::Rejected {
                    path,
                    reason: "the file was removed; keeping the last loaded data".into(),
                },
                Ok(None) => continue,
            };
            reloads.push(reload);
        }
        reloads
    }

    /// Read every followed file and list the paths whose content changed
    /// since the last poll, including `steelgum.json`, without loading them.
    /// For a tool that reloads through its own project operations.
    pub fn changes(&mut self) -> Vec<PathBuf> {
        let (_, changes) = self.detect();
        changes.into_iter().map(|change| change.path).collect()
    }

    /// Update the followed set, read every followed file and record its new
    /// fingerprint. Returns a manifest problem not reported before, and the
    /// files that changed.
    fn detect(&mut self) -> (Option<Reload>, Vec<Change>) {
        let manifest_issue = self.refresh_documents();
        let mut changes = Vec::new();
        let paths: Vec<PathBuf> = self.files.keys().cloned().collect();
        for path in paths {
            // One read gives both the fingerprint and the text, so they always agree.
            let read = self.read(&path);
            let seen = Seen::of(&read);
            let Some((source, previous)) = self.files.get_mut(&path) else {
                continue;
            };
            if *previous == seen {
                continue;
            }
            let was_present = matches!(previous, Seen::Content(_));
            *previous = seen;
            changes.push(Change {
                path,
                source: source.clone(),
                read,
                was_present,
            });
        }
        (manifest_issue, changes)
    }

    /// Follow documents the manifest added and drop those it no longer lists.
    /// Returns a manifest problem the first time it is seen.
    fn refresh_documents(&mut self) -> Option<Reload> {
        let listed = match crate::documents::registered(&self.root) {
            Ok(listed) => listed,
            Err(error) => {
                let reason = ErrorChain(&error).to_string();
                if self.manifest_error.as_ref() == Some(&reason) {
                    return None;
                }
                self.manifest_error = Some(reason.clone());
                return Some(Reload::Rejected {
                    path: MANIFEST_FILE.into(),
                    reason: format!("{reason}; keeping the documents it listed before"),
                });
            }
        };
        self.manifest_error = None;
        self.files.retain(|path, (source, _)| match source {
            Source::Manifest | Source::Scene => true,
            Source::Document(_) => listed.iter().any(|(listed, _)| listed == path),
        });
        for (path, kind) in listed {
            // A newly listed file counts as changed from missing, so it reports once it exists.
            self.files
                .entry(path)
                .or_insert((Source::Document(kind), Seen::Missing));
        }
        None
    }

    /// The file's bytes, `None` when it does not exist, or why it could not be read.
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(self.root.join(path)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("could not read the file: {}", ErrorChain(&error))),
        }
    }

    /// Load a changed document or scene. The manifest never reaches here.
    fn load(&self, path: &Path, source: &Source, bytes: Vec<u8>) -> Reload {
        let rejected = |reason: String| Reload::Rejected {
            path: path.to_owned(),
            reason,
        };
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => {
                return rejected(format!(
                    "the file is not UTF-8 text: {}",
                    ErrorChain(&error)
                ));
            }
        };
        match source {
            Source::Document(kind) => match self.load_document(path, kind, &text) {
                Ok(value) => Reload::Document {
                    path: path.to_owned(),
                    kind: kind.clone(),
                    value,
                },
                Err(reason) => rejected(reason),
            },
            Source::Scene => match self.load_scene(&text) {
                Ok(scene) => Reload::Scene {
                    path: path.to_owned(),
                    scene,
                },
                Err(reason) => rejected(reason),
            },
            Source::Manifest => rejected("the manifest reloads through its documents".into()),
        }
    }

    fn load_document(&self, path: &Path, kind: &str, text: &str) -> Result<Value, String> {
        let kinds = crate::documents::project_kinds(&self.root)
            .map_err(|error| ErrorChain(&error).to_string())?;
        let kind = kinds
            .get(kind)
            .ok_or_else(|| format!("unknown document kind {kind:?}"))?;
        let value = crate::json_text::parse_value(text.as_bytes())
            .map_err(|error| ErrorChain(&error).to_string())?;
        kind.load(
            value,
            &KindContext {
                root: &self.root,
                document: path,
                named_files: crate::kinds::NamedFiles::Check,
            },
        )
        .map_err(|error| ErrorChain(&error).to_string())
    }

    /// A scene the renderer and game rules can use: it parses, names only
    /// materials the library defines, and its typed properties are declared.
    fn load_scene(&self, text: &str) -> Result<Scene, String> {
        let scene = Scene::from_json(text).map_err(|error| ErrorChain(&error).to_string())?;
        let library =
            MaterialLibrary::load(&self.root).map_err(|error| ErrorChain(&error).to_string())?;
        check_references(library.as_ref(), &scene)
            .map_err(|error| ErrorChain(&error).to_string())?;
        if let Some(manifest) =
            ProjectManifest::discover(&self.root).map_err(|error| ErrorChain(&error).to_string())?
        {
            crate::object_properties::validate_scene(&manifest.object_properties, &scene)
                .map_err(|error| ErrorChain(&error).to_string())?;
            if let Some(input) = &manifest.input {
                let problems = crate::interaction::check_actions(&scene, input);
                if !problems.is_empty() {
                    return Err(SceneError::Problems(problems).to_string());
                }
            }
        }
        Ok(scene)
    }
}

#[cfg(test)]
mod tests;

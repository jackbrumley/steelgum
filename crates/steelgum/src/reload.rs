//! Watching a project's data so a running game can apply edits live.
//!
//! [`ProjectWatcher`] follows the documents of registered kinds that the
//! project lists, such as `materials.json`, and the scenes a game says it
//! shows. When a file's content changes, the watcher loads it with the same
//! validation tools use and reports the new data, or why it was rejected.
//! A game keeps its last valid data when a change is rejected.
//!
//! The watcher reads files only when its owner polls, so the owner picks the
//! rate and a test can drive it step by step. Content is compared by SHA-256,
//! so saving identical bytes reports nothing.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::Scene;
use crate::error_chain::ErrorChain;
use crate::kinds::{self, KindContext};
use crate::materials::{MaterialLibrary, check_references};
use crate::project::{MANIFEST_FILE, ProjectManifest};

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
    Document(String),
    Scene,
}

/// Follows a project's registered documents and the scenes a game shows.
pub struct ProjectWatcher {
    root: PathBuf,
    files: BTreeMap<PathBuf, (Source, Seen)>,
    /// The last manifest problem reported, so a broken manifest is reported once.
    manifest_error: Option<String>,
}

impl ProjectWatcher {
    /// Start following the project's registered documents as they are now.
    pub fn new(root: &Path) -> Result<Self, crate::documents::DocumentError> {
        let mut watcher = Self {
            root: root.to_owned(),
            files: BTreeMap::new(),
            manifest_error: None,
        };
        for (path, kind) in crate::documents::registered(root)? {
            let seen = Seen::of(&watcher.read(&path));
            watcher.files.insert(path, (Source::Document(kind), seen));
        }
        Ok(watcher)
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

    /// Read every followed file and report what changed since the last poll.
    pub fn poll(&mut self) -> Vec<Reload> {
        let mut reloads = Vec::new();
        self.refresh_documents(&mut reloads);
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
            let source = source.clone();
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

    /// Follow documents the manifest added and drop those it no longer lists.
    fn refresh_documents(&mut self, reloads: &mut Vec<Reload>) {
        let listed = match crate::documents::registered(&self.root) {
            Ok(listed) => listed,
            Err(error) => {
                let reason = ErrorChain(&error).to_string();
                if self.manifest_error.as_ref() != Some(&reason) {
                    self.manifest_error = Some(reason.clone());
                    reloads.push(Reload::Rejected {
                        path: MANIFEST_FILE.into(),
                        reason: format!("{reason}; keeping the documents it listed before"),
                    });
                }
                return;
            }
        };
        self.manifest_error = None;
        self.files.retain(|path, (source, _)| match source {
            Source::Scene => true,
            Source::Document(_) => listed.iter().any(|(listed, _)| listed == path),
        });
        for (path, kind) in listed {
            // A newly listed file counts as changed from missing, so it reports once it exists.
            self.files
                .entry(path)
                .or_insert((Source::Document(kind), Seen::Missing));
        }
    }

    /// The file's bytes, `None` when it does not exist, or why it could not be read.
    fn read(&self, path: &Path) -> Result<Option<Vec<u8>>, String> {
        match std::fs::read(self.root.join(path)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("could not read the file: {}", ErrorChain(&error))),
        }
    }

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
        }
    }

    fn load_document(&self, path: &Path, kind: &str, text: &str) -> Result<Value, String> {
        let kind = kinds::engine()
            .get(kind)
            .ok_or_else(|| format!("unknown document kind {kind:?}"))?;
        let value = serde_json::from_str(text).map_err(|error| ErrorChain(&error).to_string())?;
        kind.load(
            value,
            &KindContext {
                root: &self.root,
                document: path,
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
        }
        Ok(scene)
    }
}

#[cfg(test)]
mod tests;

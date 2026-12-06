//! Finding every authored file of a registered kind in a project, by each
//! kind's [`Location`], for the project upgrade.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::UpgradeError;
use crate::kinds::{Kind, KindRegistry, Location, Scope};

/// One project file and the kind its location gives it.
pub(super) struct Found<'a> {
    pub path: PathBuf,
    pub kind: &'a Kind,
}

/// The `data_documents` entry fields that place a document of a kind.
#[derive(Deserialize)]
struct Declared {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    folder: Option<PathBuf>,
}

/// Every authored file of a registered kind, the manifest excluded. The
/// manifest `manifest` (already upgraded) names the starting scene and the
/// declared data documents.
pub(super) fn authored_files<'a>(
    root: &Path,
    registry: &'a KindRegistry,
    manifest: &Value,
) -> Result<Vec<Found<'a>>, UpgradeError> {
    let files = crate::identity::files::project_files(root, Path::new(""))
        .map_err(|source| UpgradeError::Files { source })?;
    let declared = declared(manifest)?;
    let mut found: Vec<Found<'a>> = Vec::new();
    for kind in registry
        .iter()
        .filter(|kind| kind.scope() == Scope::Authored)
    {
        let paths: Vec<PathBuf> = match kind.location() {
            Location::Fixed(path) if path == crate::project::MANIFEST_FILE => continue,
            Location::Fixed(path) => files
                .iter()
                .filter(|file| file.as_path() == Path::new(path))
                .cloned()
                .collect(),
            Location::Folder(folder) => json_in(&files, Path::new(folder)),
            Location::Patterns(patterns) => files
                .iter()
                .filter(|file| patterns.iter().any(|pattern| matches(pattern, file)))
                .cloned()
                .collect(),
            Location::Scenes => scenes(root, manifest)?,
            Location::Declared => declared
                .iter()
                .filter(|entry| entry.kind.as_deref() == Some(kind.id()))
                .flat_map(|entry| match (&entry.path, &entry.folder) {
                    (Some(path), _) => vec![path.clone()],
                    (None, Some(folder)) => json_in(&files, folder),
                    (None, None) => Vec::new(),
                })
                .collect(),
            Location::UserState(_) => continue,
        };
        for path in paths {
            if let Some(other) = found.iter().find(|other| other.path == path) {
                return Err(UpgradeError::TwoKinds {
                    path,
                    first: other.kind.id().to_owned(),
                    second: kind.id().to_owned(),
                });
            }
            found.push(Found { path, kind });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn declared(manifest: &Value) -> Result<Vec<Declared>, UpgradeError> {
    let Some(entries) = manifest.get("data_documents") else {
        return Ok(Vec::new());
    };
    serde_json::from_value(entries.clone()).map_err(|source| UpgradeError::Parse {
        path: PathBuf::from(crate::project::MANIFEST_FILE),
        source,
    })
}

/// The scene files: the starting scene, every JSON file under `scenes/`,
/// and scene files beside the starting scene.
fn scenes(root: &Path, manifest: &Value) -> Result<Vec<PathBuf>, UpgradeError> {
    let start = manifest
        .get("scene")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| UpgradeError::Manifest {
            reason: "steelgum.json names no starting \"scene\" path".into(),
        })?;
    let paths = crate::scene_directory::scene_paths(root, &[start])
        .map_err(|source| UpgradeError::Scenes { source })?;
    Ok(paths
        .into_iter()
        .filter(|path| root.join(path).is_file())
        .collect())
}

/// The JSON files directly inside `folder`.
fn json_in(files: &[PathBuf], folder: &Path) -> Vec<PathBuf> {
    files
        .iter()
        .filter(|file| file.parent() == Some(folder))
        .filter(|file| {
            file.extension()
                .is_some_and(|extension| extension == "json")
        })
        .cloned()
        .collect()
}

/// Whether a project-relative path matches a location pattern: `**`
/// matches any number of folders, and `*` any text within one name.
pub(super) fn matches(pattern: &str, path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let pattern: Vec<&str> = pattern.split('/').collect();
    match_parts(&pattern, &parts)
}

fn match_parts(pattern: &[&str], parts: &[String]) -> bool {
    match pattern.split_first() {
        None => parts.is_empty(),
        Some((&"**", rest)) => (0..=parts.len()).any(|skip| match_parts(rest, &parts[skip..])),
        Some((first, rest)) => parts
            .split_first()
            .is_some_and(|(part, others)| match_name(first, part) && match_parts(rest, others)),
    }
}

fn match_name(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((prefix, suffix)) => {
            name.len() >= prefix.len() + suffix.len()
                && name.starts_with(prefix)
                && name.ends_with(suffix)
        }
    }
}

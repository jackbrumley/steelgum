//! Finding every authored file of a registered kind in a project, by each
//! kind's [`Location`], for the project upgrade.
//!
//! Scenes live under `scenes/`. An older project could keep its starting
//! scene, and scene files beside it, elsewhere: the upgrade finds those
//! through the stored manifest and moves each one to `scenes/` under the
//! same file name.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use super::UpgradeError;
use crate::kinds::{Kind, KindRegistry, Location, Scope, pattern};
use crate::scene_directory::{SCENE_FOLDER, require_scene_folder, scene_paths};

/// One project file and the kind its location gives it.
pub(super) struct Found<'a> {
    pub path: PathBuf,
    /// Where the upgrade writes it: `path`, or the place under `scenes/` a
    /// scene outside that folder moves to.
    pub destination: PathBuf,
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
/// manifest `manifest`, as stored before the upgrade, names the declared
/// data documents and, in an older project, a starting scene outside
/// `scenes/`.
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
        let paths = match kind.location() {
            Location::Scenes => scenes(root, manifest)?,
            location => location_paths(location, &files, &declared, kind)
                .into_iter()
                .map(|path| (path.clone(), path))
                .collect(),
        };
        for (path, destination) in paths {
            if let Some(other) = found
                .iter()
                .find(|other| other.path == path || other.destination == destination)
            {
                return Err(UpgradeError::TwoKinds {
                    path,
                    first: other.kind.id().to_owned(),
                    second: kind.id().to_owned(),
                });
            }
            found.push(Found {
                path,
                destination,
                kind,
            });
        }
    }
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

/// The files at a location other than the manifest's and the scenes'.
fn location_paths(
    location: Location,
    files: &[PathBuf],
    declared: &[Declared],
    kind: &Kind,
) -> Vec<PathBuf> {
    match location {
        Location::Fixed(path) if path == crate::project::MANIFEST_FILE => Vec::new(),
        Location::Fixed(path) => files
            .iter()
            .filter(|file| file.as_path() == Path::new(path))
            .cloned()
            .collect(),
        Location::Folder(folder) => json_in(files, Path::new(folder)),
        Location::Patterns(patterns) => files
            .iter()
            .filter(|file| {
                patterns
                    .iter()
                    .any(|pattern| pattern::matches(pattern, file))
            })
            .cloned()
            .collect(),
        Location::Declared => declared
            .iter()
            .filter(|entry| entry.kind.as_deref() == Some(kind.id()))
            .flat_map(|entry| match (&entry.path, &entry.folder) {
                (Some(path), _) => vec![path.clone()],
                (None, Some(folder)) => json_in(files, folder),
                (None, None) => Vec::new(),
            })
            .collect(),
        Location::Scenes | Location::UserState(_) | Location::Exchange(_) => Vec::new(),
    }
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

/// Every scene with the path the upgrade writes it at: the files under
/// `scenes/` stay, and a starting scene outside it, with the scene files
/// beside it, moves into it.
fn scenes(root: &Path, manifest: &Value) -> Result<Vec<(PathBuf, PathBuf)>, UpgradeError> {
    let listed = scene_paths(root).map_err(|source| UpgradeError::Scenes { source })?;
    let mut paths: Vec<(PathBuf, PathBuf)> = listed
        .into_iter()
        .map(|path| (path.clone(), path))
        .collect();
    for path in outside_scenes(root, manifest)? {
        let name = path.file_name().ok_or_else(|| UpgradeError::Manifest {
            reason: format!("the starting scene {} has no file name", path.display()),
        })?;
        let destination = Path::new(SCENE_FOLDER).join(name);
        if let Some((other, _)) = paths.iter().find(|(_, taken)| *taken == destination) {
            return Err(UpgradeError::SceneMove {
                path,
                destination,
                other: other.clone(),
            });
        }
        paths.push((path, destination));
    }
    Ok(paths)
}

/// The scene files an older project keeps outside `scenes/`: the starting
/// scene its manifest names by path, and the JSON files with an `objects`
/// list beside it.
fn outside_scenes(root: &Path, manifest: &Value) -> Result<Vec<PathBuf>, UpgradeError> {
    let Some(start) = manifest
        .get("scene")
        .and_then(Value::as_str)
        .filter(|text| crate::identity::Uuid::parse(text).is_err())
        .map(PathBuf::from)
    else {
        return Ok(Vec::new());
    };
    if require_scene_folder(&start).is_ok() {
        return Ok(Vec::new());
    }
    crate::project::validate_relative(&start).map_err(|error| UpgradeError::Manifest {
        reason: format!(
            "the starting scene: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ),
    })?;
    let folder = start.parent().unwrap_or(Path::new(""));
    let entries = root
        .join(folder)
        .read_dir()
        .map_err(|source| UpgradeError::Read {
            path: folder.to_owned(),
            source,
        })?;
    let mut paths = vec![start.clone()];
    for entry in entries {
        let entry = entry.map_err(|source| UpgradeError::Read {
            path: folder.to_owned(),
            source,
        })?;
        let path = folder.join(entry.file_name());
        if path != start
            && path
                .extension()
                .is_some_and(|extension| extension == "json")
            && entry.path().is_file()
            && has_objects(&entry.path())
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

/// Point the upgraded manifest's scene paths at the places the scenes in
/// `found` move to: the starting scene, and the scene of each gameplay
/// binding and each rendering profile. Returns whether any path changed.
pub(super) fn follow_scene_moves(manifest: &mut Value, found: &[Found<'_>]) -> bool {
    let mut sites = vec!["/scene".to_owned()];
    for list in ["/gameplay_bindings", "/rendering/scenes"] {
        let count = manifest
            .pointer(list)
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        sites.extend((0..count).map(|at| format!("{list}/{at}/scene")));
    }
    let mut changed = false;
    for site in sites {
        let Some(field) = manifest.pointer_mut(&site) else {
            continue;
        };
        let Some(moved) = field.as_str().and_then(|path| {
            found
                .iter()
                .find(|file| file.path != file.destination && file.path == Path::new(path))
        }) else {
            continue;
        };
        *field = Value::String(crate::identity::files::slash_path(&moved.destination));
        changed = true;
    }
    changed
}

fn has_objects(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| crate::json_text::parse_value(text.as_bytes()).ok())
        .is_some_and(|value| value.get("objects").is_some_and(Value::is_array))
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

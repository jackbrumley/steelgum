//! Scene files: discovery, loading, per-scene references and the links
//! and gameplay bindings that span scenes.

use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{CompatibilityReport, Problem, ProblemKind, check_version, field_problems, read_json};
use crate::gameplay_bindings::validate_gameplay_bindings;
use crate::materials::{MaterialError, MaterialLibrary, check_references};
use crate::project::{MANIFEST_FILE, ProjectManifest, validate_relative};
use crate::scene_links::LinkedScenes;
use crate::{SCENE_VERSION, Scene, SceneDocument, SceneError};
use steelgum_platform::error_chain::ErrorChain;

/// The folder every project keeps its scenes in.
const SCENE_FOLDER: &str = "scenes";

pub(super) fn check(
    root: &Path,
    manifest: Option<&ProjectManifest>,
    start: Option<&Path>,
    materials: Option<&Option<MaterialLibrary>>,
    report: &mut CompatibilityReport,
) {
    let paths = match scene_paths(root, start) {
        Ok(paths) => paths,
        Err(problem) => {
            report.error(problem);
            return;
        }
    };
    let hidden = |id: &str| {
        manifest
            .and_then(|manifest| manifest.rendering.as_deref())
            .is_some_and(|rendering| rendering.editor_only(id))
    };
    let mut all_loaded = true;
    for path in &paths {
        let Some(scene) = load(root, path, report) else {
            all_loaded = false;
            continue;
        };
        if let Some(library) = materials {
            material_references(path, library.as_ref(), &scene, report);
        }
        if let Some(manifest) = manifest
            && let Err(error) =
                crate::object_properties::validate_scene(&manifest.object_properties, &scene)
        {
            report.error(Problem::new(
                path,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
        }
        if let Some(manifest) = manifest {
            interactable_actions(path, manifest, &scene, report);
        }
        for [a, b] in scene.rendered_coplanar_overlaps(hidden) {
            report.warnings.push(Problem {
                objects: vec![a.id.clone(), b.id.clone()],
                ..Problem::new(
                    path,
                    ProblemKind::CoplanarFaces,
                    "These boxes share an outward face on the same plane and can flicker.",
                )
            });
        }
    }
    // Links and bindings reread the scenes, so a broken scene would be
    // reported twice. They are checked once every scene loads.
    if let Some(manifest) = manifest
        && all_loaded
    {
        links_and_bindings(root, manifest, report);
    }
}

fn load(root: &Path, path: &Path, report: &mut CompatibilityReport) -> Option<Scene> {
    let (text, value) = read_json(root, path, report)?;
    let version_ok = check_version(path, &value, "scene", SCENE_VERSION, report);
    let fields = field_problems(&text, |text| {
        serde_json::from_str::<SceneDocument>(text).map(drop)
    });
    if !report.fields(path, fields) || !version_ok {
        return None;
    }
    match Scene::from_json(&text) {
        Ok(scene) => Some(scene),
        Err(SceneError::Problems(problems)) => {
            for problem in problems {
                report.error(
                    Problem::new(path, ProblemKind::Invalid, problem.message).at(problem.pointer),
                );
            }
            None
        }
        Err(error) => {
            report.error(Problem::new(
                path,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
            None
        }
    }
}

/// Interactables must name input actions the project declares. Without an
/// `input` section the game's default input decides, which only its runner
/// knows, so that is a warning to check by playing.
fn interactable_actions(
    path: &Path,
    manifest: &ProjectManifest,
    scene: &Scene,
    report: &mut CompatibilityReport,
) {
    let Some(input) = &manifest.input else {
        if scene
            .objects()
            .iter()
            .any(|object| object.interactable.is_some())
        {
            report.warnings.push(Problem::new(
                path,
                ProblemKind::Reference,
                "The project declares no input section, so interactable actions are checked against the game's default input when it starts.",
            ));
        }
        return;
    };
    for problem in crate::interaction::check_actions(scene, input) {
        report
            .error(Problem::new(path, ProblemKind::Reference, problem.message).at(problem.pointer));
    }
}

fn material_references(
    path: &Path,
    library: Option<&MaterialLibrary>,
    scene: &Scene,
    report: &mut CompatibilityReport,
) {
    let Err(error) = check_references(library, scene) else {
        return;
    };
    let index = match &error {
        MaterialError::UnknownMaterial { object, .. } => {
            scene.objects().iter().position(|item| item.id == *object)
        }
        _ => None,
    };
    let problem = Problem::new(path, ProblemKind::Reference, ErrorChain(&error).to_string());
    // Point at the object's material when the error names one; otherwise
    // the problem is the scene file's as a whole.
    report.error(match index {
        Some(index) => problem.at(format!("/objects/{index}/material")),
        None => problem,
    });
}

fn links_and_bindings(root: &Path, manifest: &ProjectManifest, report: &mut CompatibilityReport) {
    match LinkedScenes::load(root, &manifest.scene) {
        Ok(linked) => {
            if let Err(error) =
                validate_gameplay_bindings(root, &manifest.gameplay_bindings, &linked)
            {
                report.error(
                    Problem::new(
                        MANIFEST_FILE,
                        ProblemKind::Reference,
                        ErrorChain(&error).to_string(),
                    )
                    .at("/gameplay_bindings"),
                );
            }
        }
        Err(error) => report.error(Problem::new(
            &manifest.scene,
            ProblemKind::Reference,
            ErrorChain(&error).to_string(),
        )),
    }
}

/// The starting scene, every JSON file under `scenes/`, and scene files
/// beside the starting scene when it lives elsewhere.
///
/// Files under `scenes/` are all checked, so a scene a newer engine wrote is
/// reported rather than skipped. Elsewhere only files with an `objects` list
/// count, because that folder may hold other JSON.
fn scene_paths(root: &Path, start: Option<&Path>) -> Result<Vec<PathBuf>, Problem> {
    let start = start.filter(|path| validate_relative(path).is_ok());
    let mut paths: Vec<PathBuf> = start.into_iter().map(Path::to_owned).collect();
    let mut folders = vec![(PathBuf::from(SCENE_FOLDER), true)];
    if let Some(folder) = start
        .and_then(Path::parent)
        .filter(|folder| !folder.starts_with(SCENE_FOLDER))
    {
        folders.push((folder.to_owned(), false));
    }
    let unreadable = |folder: &Path, error: std::io::Error| {
        Problem::new(
            folder,
            ProblemKind::Unreadable,
            format!("could not list the folder: {}", ErrorChain(&error)),
        )
    };
    let resolved_root = root
        .canonicalize()
        .map_err(|error| unreadable(Path::new(""), error))?;
    while let Some((folder, all_json)) = folders.pop() {
        let absolute = root.join(&folder);
        if !absolute.is_dir() {
            continue;
        }
        let inside = absolute
            .canonicalize()
            .map_err(|error| unreadable(&folder, error))?
            .starts_with(&resolved_root);
        if !inside {
            continue;
        }
        let entries = absolute
            .read_dir()
            .map_err(|error| unreadable(&folder, error))?;
        for entry in entries {
            let entry = entry.map_err(|error| unreadable(&folder, error))?;
            let kind = entry
                .file_type()
                .map_err(|error| unreadable(&folder, error))?;
            let path = folder.join(entry.file_name());
            if kind.is_dir() && all_json {
                folders.push((path, true));
            } else if kind.is_file()
                && path.extension().is_some_and(|value| value == "json")
                && (all_json || has_objects(&entry.path()))
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths.dedup();
    Ok(paths)
}

fn has_objects(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|value| value.get("objects").is_some_and(Value::is_array))
}

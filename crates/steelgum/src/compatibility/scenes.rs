//! Scene files: discovery, loading, per-scene references and the links
//! and gameplay bindings that span scenes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{
    CompatibilityReport, Problem, ProblemKind, check_header, check_version, field_problems,
    read_json,
};
use crate::gameplay_bindings::validate_gameplay_bindings;
use crate::identity::Uuid;
use crate::materials::{MaterialError, MaterialLibrary, check_references};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use crate::scene_directory::{SCENE_FOLDER, SceneDirectory};
use crate::scene_links::{LinkedScenes, scene_paths};
use crate::{SCENE_VERSION, Scene, SceneDocument, SceneError};
use steelgum_platform::error_chain::ErrorChain;

pub(super) fn check(
    root: &Path,
    manifest: Option<&ProjectManifest>,
    materials: Option<&Option<MaterialLibrary>>,
    report: &mut CompatibilityReport,
) {
    let paths = match scene_paths(root) {
        Ok(paths) => paths,
        Err(error) => {
            report.error(Problem::new(
                SCENE_FOLDER,
                ProblemKind::Unreadable,
                ErrorChain(&error).to_string(),
            ));
            return;
        }
    };
    let hidden = |uuid: Uuid| {
        manifest
            .and_then(|manifest| manifest.rendering.as_deref())
            .is_some_and(|rendering| rendering.editor_only(uuid))
    };
    let mut all_loaded = true;
    let mut records = Records::default();
    for path in &paths {
        let Some(scene) = load(root, path, report) else {
            all_loaded = false;
            continue;
        };
        records.add(path, &scene, report);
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
    // The starting scene, links and bindings reread the scenes, so a broken
    // scene, which may be the starting one, would be reported twice. They
    // are checked once every scene loads.
    if let Some(manifest) = manifest
        && all_loaded
        && let Some((directory, start)) = starting_scene(root, manifest, report)
    {
        links_and_bindings(root, manifest, &directory, &start, report);
    }
}

/// The project's scene directory and the starting scene's file, or `None`
/// with the problem reported.
fn starting_scene(
    root: &Path,
    manifest: &ProjectManifest,
    report: &mut CompatibilityReport,
) -> Option<(SceneDirectory, PathBuf)> {
    let directory = match SceneDirectory::load(root) {
        Ok(directory) => directory,
        Err(error) => {
            report.error(Problem::new(
                SCENE_FOLDER,
                ProblemKind::Unreadable,
                ErrorChain(&error).to_string(),
            ));
            return None;
        }
    };
    match directory.starting_scene(manifest.scene) {
        Ok(start) => {
            let start = start.to_owned();
            Some((directory, start))
        }
        Err(error) => {
            report.error(
                Problem::new(
                    MANIFEST_FILE,
                    ProblemKind::Reference,
                    ErrorChain(&error).to_string(),
                )
                .at("/scene"),
            );
            None
        }
    }
}

fn load(root: &Path, path: &Path, report: &mut CompatibilityReport) -> Option<Scene> {
    let (text, value) = read_json(root, path, report)?;
    let version_ok = check_version(path, &value, "scene", SCENE_VERSION, report);
    // An older scene is reported once, with the upgrade command; its fields
    // are the older version's and would only repeat that.
    if version_ok && !check_header::<SceneDocument>(path, &value, report) {
        return None;
    }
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

fn links_and_bindings(
    root: &Path,
    manifest: &ProjectManifest,
    directory: &SceneDirectory,
    start: &Path,
    report: &mut CompatibilityReport,
) {
    match LinkedScenes::load(root, start) {
        Ok(linked) => {
            if let Err(error) =
                validate_gameplay_bindings(root, &manifest.gameplay_bindings, &linked, directory)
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
            start,
            ProblemKind::Reference,
            ErrorChain(&error).to_string(),
        )),
    }
}

/// Scene and record UUIDs are unique in the whole project, so a copied
/// scene file without new UUIDs is reported.
#[derive(Default)]
struct Records {
    seen: HashMap<Uuid, (PathBuf, String)>,
}

impl Records {
    fn add(&mut self, path: &Path, scene: &Scene, report: &mut CompatibilityReport) {
        let own = std::iter::once((scene.uuid(), "/uuid".to_owned(), "the scene".to_owned()));
        let objects = scene.objects().iter().enumerate().map(|(at, object)| {
            (
                object.uuid,
                format!("/objects/{at}/uuid"),
                object.id.clone(),
            )
        });
        let groups = scene
            .groups()
            .iter()
            .enumerate()
            .map(|(at, group)| (group.uuid, format!("/groups/{at}/uuid"), group.id.clone()));
        for (uuid, pointer, label) in own.chain(objects).chain(groups) {
            match self.seen.get(&uuid) {
                Some((first, first_label)) => report.error(
                    Problem::new(
                        path,
                        ProblemKind::Invalid,
                        format!(
                            "UUID {uuid} of {label:?} is also {first_label:?} in {}; every record needs its own UUID",
                            first.display()
                        ),
                    )
                    .at(pointer),
                ),
                None => {
                    self.seen.insert(uuid, (path.to_owned(), label));
                }
            }
        }
    }
}

//! Typed traversal of the authored model, listing every ID each file defines
//! or names with its JSON Pointer.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::files::SearchedFiles;
use super::{IdKind, Problem, RefKind, Reference};
use crate::Scene;
use crate::identity::Uuid;
use crate::identity::project_files::ProjectFiles;
use crate::materials::{MATERIALS_FILE, MaterialLibrary};
use crate::playtest::RouteInfo;
use crate::project::{MANIFEST_FILE, ProjectManifest};
use crate::scene_links::LinkedScenes;
use steelgum_platform::error_chain::ErrorChain;

#[path = "scan_scenes.rs"]
mod scenes;
use scenes::{SceneLabels, scene_references};

#[path = "scan_manifest.rs"]
mod manifest;
use manifest::{ManifestTargets, manifest_references};

/// Every typed definition and reference in the loaded files, and the files
/// whose text no longer parses.
pub(super) fn scan(files: &SearchedFiles) -> (Vec<Reference>, Vec<Problem>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    let manifest_path = Path::new(MANIFEST_FILE);
    let manifest = match ProjectManifest::parse(manifest_path, files.manifest.as_bytes()) {
        Ok(manifest) => Some(manifest),
        Err(error) => {
            problems.push(problem(manifest_path, error));
            None
        }
    };
    let actions: BTreeMap<Uuid, String> = manifest
        .iter()
        .flat_map(|manifest| manifest.input.iter())
        .flat_map(|input| input.actions.iter())
        .map(|action| (action.uuid, action.id.clone()))
        .collect();
    let loaded: BTreeMap<&Path, Scene> = (files.scenes.iter())
        .filter_map(|(path, text)| Some((path.as_path(), Scene::from_json(text).ok()?)))
        .collect();
    let materials = files
        .materials
        .as_deref()
        .and_then(|text| MaterialLibrary::parse(text).ok());
    let targets = ManifestTargets {
        scenes: &loaded,
        identified: files.identified.as_ref(),
    };
    if let Some(manifest) = &manifest {
        manifest_references(
            manifest,
            &targets,
            &mut Collector::new(manifest_path, &mut found),
        );
    }
    targets.preview_model_files(&mut Collector::new(Path::new(""), &mut found));
    let others = SceneLabels {
        scenes: &loaded,
        materials: materials.as_ref(),
        actions: &actions,
    };
    for (path, text) in &files.scenes {
        match Scene::from_json(text) {
            Ok(scene) => scene_references(&scene, &others, &mut Collector::new(path, &mut found)),
            Err(error) => problems.push(problem(
                path,
                format!("invalid scene: {}", ErrorChain(&error)),
            )),
        }
    }
    if let Some(text) = &files.materials {
        let path = Path::new(MATERIALS_FILE);
        match MaterialLibrary::parse(text) {
            Ok(library) => material_references(
                &library,
                files.identified.as_ref(),
                &mut Collector::new(path, &mut found),
            ),
            Err(error) => problems.push(problem(path, error)),
        }
    }
    for (path, text) in &files.playtests {
        let route = match RouteInfo::parse(path, text) {
            Ok(route) => route,
            Err(error) => {
                problems.push(problem(
                    path,
                    format!("invalid playtest route: {}", ErrorChain(&error)),
                ));
                continue;
            }
        };
        match route_scenes(files, path, &route) {
            Ok(reachable) => route_references(
                &route,
                &reachable,
                &loaded,
                &mut Collector::new(path, &mut found),
            ),
            Err(message) => problems.push(problem(path, message)),
        }
    }
    (found, problems)
}

fn problem(file: &Path, message: impl ToString) -> Problem {
    Problem {
        file: file.to_owned(),
        message: message.to_string(),
    }
}

/// Adds references found in one file.
pub(super) struct Collector<'a> {
    pub(super) file: &'a Path,
    found: &'a mut Vec<Reference>,
    /// The scene object or group whose entry is being read.
    pub(super) holder: Option<String>,
}

impl<'a> Collector<'a> {
    pub(super) fn new(file: &'a Path, found: &'a mut Vec<Reference>) -> Self {
        Self {
            file,
            found,
            holder: None,
        }
    }

    pub(super) fn push(
        &mut self,
        id: &str,
        pointer: String,
        kind: RefKind,
        target: IdKind,
        key: bool,
    ) {
        self.found.push(Reference {
            id: id.to_owned(),
            file: self.file.to_owned(),
            pointer,
            kind,
            label: kind.label(),
            target: Some(target),
            uuid: None,
            scenes: Vec::new(),
            key,
            holder: self.holder.clone(),
        });
    }

    pub(super) fn value(&mut self, id: &str, pointer: String, kind: RefKind, target: IdKind) {
        self.push(id, pointer, kind, target, false);
    }

    /// A record whose entry stores its UUID beside its label, or a
    /// reference that stores the UUID of the record labelled `id`.
    pub(super) fn identified(
        &mut self,
        id: &str,
        uuid: Uuid,
        pointer: String,
        kind: RefKind,
        target: IdKind,
    ) {
        self.push(id, pointer, kind, target, false);
        if let Some(last) = self.found.last_mut() {
            last.uuid = Some(uuid);
        }
    }

    pub(super) fn path(&mut self, path: &Path, pointer: String, kind: RefKind, target: IdKind) {
        self.value(&path.to_string_lossy(), pointer, kind, target);
    }

    /// A whole file that defines itself, with the UUID it stores. The
    /// collector's own file is ignored: the definition's file is `path`.
    pub(super) fn file_definition(
        &mut self,
        path: &Path,
        uuid: Uuid,
        kind: RefKind,
        target: IdKind,
    ) {
        self.found.push(Reference {
            id: path.to_string_lossy().into_owned(),
            file: path.to_owned(),
            pointer: String::new(),
            kind,
            label: kind.label(),
            target: Some(target),
            uuid: Some(uuid),
            scenes: Vec::new(),
            key: false,
            holder: None,
        });
    }

    /// An object or group in `scene`'s ID space, or every scene's when `None`.
    pub(super) fn object(
        &mut self,
        id: &str,
        pointer: String,
        kind: RefKind,
        scene: Option<&Path>,
    ) {
        let scenes: Vec<PathBuf> = scene.into_iter().map(Path::to_owned).collect();
        self.object_in(id, pointer, kind, &scenes);
    }

    /// An object or group in the ID space of each of `scenes`.
    fn object_in(&mut self, id: &str, pointer: String, kind: RefKind, scenes: &[PathBuf]) {
        self.push(id, pointer, kind, IdKind::Object, false);
        self.scoped(scenes);
    }

    pub(super) fn object_key(&mut self, id: &str, pointer: String, kind: RefKind, scene: &Path) {
        self.push(id, pointer, kind, IdKind::Object, true);
        self.scoped(&[scene.to_owned()]);
    }

    /// The UUID of the record the last definition or reference names.
    pub(super) fn identify(&mut self, uuid: crate::identity::Uuid) {
        if let Some(last) = self.found.last_mut() {
            last.uuid = Some(uuid);
        }
    }

    fn scoped(&mut self, scenes: &[PathBuf]) {
        if let Some(last) = self.found.last_mut() {
            last.scenes = scenes.to_vec();
        }
    }
}

/// Materials and their textures. A texture names a file by UUID; the
/// reference carries the file's path when a sidecar holds the UUID, and the
/// UUID itself when none does.
fn material_references(
    library: &MaterialLibrary,
    identified: Option<&ProjectFiles>,
    out: &mut Collector,
) {
    for (at, material) in library.materials.iter().enumerate() {
        let base = format!("/materials/{at}");
        let kind = RefKind::MaterialDefinition;
        out.value(&material.id, format!("{base}/id"), kind, IdKind::Material);
        out.identify(material.uuid);
        for (role, uuid) in material.textures.files() {
            let pointer = format!("{base}/textures/{role}");
            let kind = RefKind::MaterialTexture;
            match identified.and_then(|identified| identified.path(uuid).ok()) {
                Some(path) => out.path(path, pointer, kind, IdKind::Asset),
                None => out.value(&uuid.to_string(), pointer, kind, IdKind::Asset),
            }
            out.identify(uuid);
        }
    }
}

/// Every scene a play of `route` can reach, by the rule route validation
/// uses: [`LinkedScenes::reachable`] from the route's seeds, over the scenes
/// already loaded.
fn route_scenes(
    files: &SearchedFiles,
    path: &Path,
    route: &RouteInfo,
) -> Result<LinkedScenes, String> {
    let failed = |error: &crate::scene_links::LinkError| {
        format!(
            "could not follow the scenes it reaches: {}",
            ErrorChain(error)
        )
    };
    let directory = files.scene_directory().map_err(|error| failed(&error))?;
    let seeds = route
        .seeds(path, &directory)
        .map_err(|error| ErrorChain(&error).to_string())?;
    LinkedScenes::reachable_with(&seeds, &directory, |scene| files.linked_scene(scene))
        .map_err(|error| failed(&error))
}

/// The route fields Steelgum reads, each with the UUID it stores and the
/// label of the record it names. The expected trigger and door belong to
/// every scene the route can reach, a transition's exit to its `from` scene
/// and its arrival to its `to` scene. An expectation's object belongs to
/// its `scene` when it names one, and otherwise to every reachable scene.
fn route_references(
    route: &RouteInfo,
    reachable: &LinkedScenes,
    loaded: &BTreeMap<&Path, Scene>,
    out: &mut Collector,
) {
    let reachable: Vec<(&Path, &Scene)> = reachable
        .iter()
        .map(|(path, file)| (path, &file.scene))
        .collect();
    let scene_path = |uuid: Uuid| {
        loaded
            .iter()
            .find(|(_, scene)| scene.uuid() == uuid)
            .map(|(path, _)| path.to_path_buf())
    };
    let scene = |out: &mut Collector, uuid: Uuid, pointer: String, kind: RefKind| {
        let label = scene_path(uuid).map_or_else(
            || uuid.to_string(),
            |path| path.to_string_lossy().into_owned(),
        );
        out.identified(&label, uuid, pointer, kind, IdKind::Scene);
    };
    let object =
        |out: &mut Collector, uuid: Uuid, pointer: String, kind: RefKind, within: Option<Uuid>| {
            // A field that names its scene looks in that scene, reached or not;
            // any other in every scene the route reaches.
            let candidates: Vec<(&Path, &Scene)> = match within {
                Some(within) => loaded
                    .iter()
                    .filter(|(_, scene)| scene.uuid() == within)
                    .map(|(path, scene)| (*path, scene))
                    .collect(),
                None => reachable.clone(),
            };
            let label = candidates
                .iter()
                .find_map(|(_, scene)| scene.label_of(uuid))
                .map_or_else(|| uuid.to_string(), str::to_owned);
            out.identified(&label, uuid, pointer, kind, IdKind::Object);
            let scenes: Vec<PathBuf> = candidates
                .iter()
                .map(|(path, _)| path.to_path_buf())
                .collect();
            out.scoped(&scenes);
        };
    if let Some(uuid) = route.scene {
        scene(out, uuid, "/scene".into(), RefKind::PlaytestScene);
    }
    let expected = [
        ("expected_trigger", route.expected_trigger),
        ("expected_door", route.expected_door),
    ];
    for (field, uuid) in expected {
        if let Some(uuid) = uuid {
            object(
                out,
                uuid,
                format!("/{field}"),
                RefKind::PlaytestObject,
                None,
            );
        }
    }
    for (base, expectation) in route.expectations() {
        if let Some(uuid) = expectation.scene {
            scene(
                out,
                uuid,
                format!("{base}/scene"),
                RefKind::PlaytestExpectScene,
            );
        }
        if let Some(uuid) = expectation.object {
            let pointer = format!("{base}/object");
            object(
                out,
                uuid,
                pointer,
                RefKind::PlaytestExpectObject,
                expectation.scene,
            );
        }
    }
    for (at, transition) in route.expected_transitions.iter().enumerate() {
        let base = format!("/expected_transitions/{at}");
        for (field, uuid) in [("from", transition.from), ("to", transition.to)] {
            scene(
                out,
                uuid,
                format!("{base}/{field}"),
                RefKind::PlaytestTransitionScene,
            );
        }
        if let Some(exit) = transition.exit {
            let pointer = format!("{base}/exit");
            object(
                out,
                exit,
                pointer,
                RefKind::PlaytestExit,
                Some(transition.from),
            );
        }
        if let Some(arrival) = transition.arrival {
            let pointer = format!("{base}/arrival");
            object(
                out,
                arrival,
                pointer,
                RefKind::PlaytestArrival,
                Some(transition.to),
            );
        }
    }
}

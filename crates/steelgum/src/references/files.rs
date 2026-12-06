//! The authored files a reference search reads, loaded once into memory so a
//! rename can check its whole result before writing anything.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{CodeReference, IdKind, Problem, RefKind, Reference, ReferenceError, code};
use crate::Scene;
use crate::identity::project_files::ProjectFiles;
use crate::playtest::RouteInfo;
use crate::project::{MANIFEST_FILE, ProjectManifest, resolve_project_path, validate_relative};
use crate::scene_links::{LinkError, SceneFile};
use steelgum_platform::error_chain::ErrorChain;

/// The folder scenes live in by convention, besides the starting scene's own.
const SCENE_FOLDER: &str = "scenes";

/// The text of every file a search covers, keyed by project-relative path.
#[derive(Clone, Debug)]
pub(super) struct SearchedFiles {
    pub manifest: String,
    pub scenes: BTreeMap<PathBuf, String>,
    pub materials: Option<String>,
    /// The UUID of every identified file, in a `.uid` sidecar or inside
    /// the file as a preview model keeps it, which turns file UUIDs into
    /// paths. `None` when they could not be read; the problem is listed.
    pub identified: Option<ProjectFiles>,
    pub playtests: BTreeMap<PathBuf, String>,
    pub data: BTreeMap<PathBuf, String>,
    /// The game's code files, searched for string literals only.
    pub code: BTreeMap<PathBuf, String>,
    pub problems: Vec<Problem>,
}

/// Which files a search covered.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Searched {
    pub scenes: Vec<PathBuf>,
    pub playtests: Vec<PathBuf>,
    pub data_documents: Vec<PathBuf>,
    pub materials: bool,
    pub code: CodeSearched,
}

/// The game code files searched for string literals. A game has many, so
/// only their count and the files that matched are listed unless asked.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CodeSearched {
    pub count: usize,
    /// The code files with a match, each once.
    pub matched: Vec<PathBuf>,
    /// Every code file searched, in a verbose search.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<PathBuf>>,
}

impl SearchedFiles {
    pub fn load(root: &Path) -> Result<Self, ReferenceError> {
        let (manifest, text) =
            ProjectManifest::discover_with_text(root)?.ok_or(ReferenceError::NoManifest)?;
        let mut files = Self {
            manifest: text,
            scenes: BTreeMap::new(),
            materials: None,
            identified: None,
            playtests: BTreeMap::new(),
            data: BTreeMap::new(),
            code: BTreeMap::new(),
            problems: Vec::new(),
        };
        files.load_identified(root);
        files.load_materials(root);
        files.load_playtests(root);
        files.load_data(root, &manifest);
        files.load_scenes(root, &manifest);
        files.load_code(root);
        Ok(files)
    }

    fn load_code(&mut self, root: &Path) {
        let paths = match code::code_files(root) {
            Ok(paths) => paths,
            Err(message) => return self.problem(".", message),
        };
        for path in paths {
            match std::fs::read_to_string(root.join(&path)) {
                Ok(text) => {
                    self.code.insert(path, text);
                }
                Err(error) => self.problem(path, format!("could not read: {}", ErrorChain(&error))),
            }
        }
    }

    fn problem(&mut self, file: impl Into<PathBuf>, message: impl Into<String>) {
        self.problems.push(Problem {
            file: file.into(),
            message: message.into(),
        });
    }

    fn load_identified(&mut self, root: &Path) {
        match ProjectFiles::load(root) {
            Ok(identified) => self.identified = Some(identified),
            Err(error) => self.problem(".", ErrorChain(&error).to_string()),
        }
    }

    fn load_materials(&mut self, root: &Path) {
        let path = Path::new(crate::materials::MATERIALS_FILE);
        if !root.join(path).exists() {
            return;
        }
        match read(root, path) {
            Ok(text) => self.materials = Some(text),
            Err(message) => self.problem(path, message),
        }
    }

    fn load_playtests(&mut self, root: &Path) {
        let routes = match crate::playtest::routes(root) {
            Ok(routes) => routes,
            Err(error) => {
                return self.problem(
                    crate::playtest::ROUTE_DIRECTORY,
                    ErrorChain(&error).to_string(),
                );
            }
        };
        for route in routes {
            match read(root, &route) {
                Ok(text) => {
                    self.playtests.insert(route, text);
                }
                Err(message) => self.problem(route, message),
            }
        }
    }

    fn load_data(&mut self, root: &Path, manifest: &ProjectManifest) {
        for document in &manifest.data_documents {
            let paths = match (&document.path, &document.folder) {
                (Some(path), _) => vec![path.clone()],
                (None, Some(folder)) => match json_files(root, folder) {
                    Ok(paths) => paths,
                    Err(message) => {
                        self.problem(folder, message);
                        continue;
                    }
                },
                (None, None) => continue,
            };
            for path in paths {
                if self.playtests.contains_key(&path) || self.data.contains_key(&path) {
                    continue;
                }
                match read(root, &path) {
                    Ok(text) => {
                        self.data.insert(path, text);
                    }
                    Err(message) => self.problem(path, message),
                }
            }
        }
    }

    /// The starting scene, every scene file in the scene folders, and every
    /// scene the manifest, a playtest route or a scene exit names.
    fn load_scenes(&mut self, root: &Path, manifest: &ProjectManifest) {
        let mut named: Vec<PathBuf> = vec![manifest.scene.clone()];
        named.extend(manifest.gameplay_bindings.iter().map(|b| b.scene.clone()));
        if let Some(rendering) = &manifest.rendering {
            named.extend(rendering.scenes.iter().map(|scene| scene.scene.clone()));
        }
        // The typed scan reports, once, a route that fails to parse or
        // whose scenes cannot be named, so those are passed over here.
        for (route, text) in &self.playtests {
            let Ok(info) = RouteInfo::parse(route, text) else {
                continue;
            };
            let Ok(seeds) = info.seeds(route) else {
                continue;
            };
            named.extend(seeds);
        }
        let mut folders = vec![PathBuf::from(SCENE_FOLDER)];
        if let Some(parent) = manifest.scene.parent()
            && !parent.starts_with(SCENE_FOLDER)
        {
            folders.push(parent.to_owned());
        }
        // Named scenes first, so a named file is always checked as a scene.
        let mut seen = BTreeSet::new();
        self.add_named(root, &mut named, &mut seen);
        for folder in folders {
            let found = match scene_candidates(root, &folder) {
                Ok(found) => found,
                Err(message) => {
                    self.problem(folder, message);
                    continue;
                }
            };
            for path in found {
                if !self.known(&path) && seen.insert(path.clone()) {
                    self.add_scene(root, path, false);
                }
            }
        }
    }

    fn add_named(&mut self, root: &Path, named: &mut Vec<PathBuf>, seen: &mut BTreeSet<PathBuf>) {
        while let Some(path) = named.pop() {
            if seen.insert(path.clone()) {
                self.add_scene(root, path, true);
            }
        }
    }

    /// Whether a file already belongs to another category.
    fn known(&self, path: &Path) -> bool {
        path == Path::new(MANIFEST_FILE)
            || path == Path::new(crate::materials::MATERIALS_FILE)
            || self.playtests.contains_key(path)
            || self.data.contains_key(path)
    }

    /// Read a scene. Exits name scenes by UUID, and every scene lives in the
    /// scene folders or is named by path, so none is found through one. A file found by
    /// listing a folder that is JSON without `objects` is not a scene and is
    /// passed over; a named scene that fails to load is always a problem.
    fn add_scene(&mut self, root: &Path, path: PathBuf, named: bool) {
        let text = match read(root, &path) {
            Ok(text) => text,
            Err(message) => return self.problem(path, message),
        };
        match Scene::from_json(&text) {
            Ok(_) => {
                self.scenes.insert(path, text);
            }
            Err(error) => {
                let other_json = serde_json::from_str::<serde_json::Value>(&text)
                    .is_ok_and(|value| value.get("objects").is_none());
                if named || !other_json {
                    self.problem(path, format!("invalid scene: {}", ErrorChain(&error)));
                }
            }
        }
    }

    /// A definition for an ID that is a project file path.
    pub fn file_definition(&self, root: &Path, id: &str) -> Option<Reference> {
        let path = PathBuf::from(id);
        validate_relative(&path).ok()?;
        if !root.join(&path).is_file() {
            return None;
        }
        // A scene file defines itself, with the UUID inside it, in the
        // typed scan.
        if self.scenes.contains_key(&path) {
            return None;
        }
        let kind = RefKind::AssetFile;
        let uuid = (self.identified.as_ref()).and_then(|identified| identified.uuid(&path));
        Some(Reference {
            id: id.to_owned(),
            file: path,
            pointer: String::new(),
            kind,
            label: kind.label(),
            target: Some(IdKind::Asset),
            uuid,
            scenes: Vec::new(),
            key: false,
            holder: None,
        })
    }

    /// Every authored file loaded: the manifest, scenes, `materials.json`,
    /// playtest routes and data documents. Code files are not authored data.
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![PathBuf::from(MANIFEST_FILE)];
        if self.materials.is_some() {
            paths.push(PathBuf::from(crate::materials::MATERIALS_FILE));
        }
        paths.extend(self.scenes.keys().cloned());
        paths.extend(self.playtests.keys().cloned());
        paths.extend(self.data.keys().cloned());
        paths
    }

    /// The files searched, with `matches` naming the code files that matched.
    pub fn searched(&self, matches: &[CodeReference], verbose: bool) -> Searched {
        let matched: BTreeSet<PathBuf> = matches.iter().map(|found| found.file.clone()).collect();
        Searched {
            scenes: self.scenes.keys().cloned().collect(),
            playtests: self.playtests.keys().cloned().collect(),
            data_documents: self.data.keys().cloned().collect(),
            materials: self.materials.is_some(),
            code: CodeSearched {
                count: self.code.len(),
                matched: matched.into_iter().collect(),
                files: verbose.then(|| self.code.keys().cloned().collect()),
            },
        }
    }

    /// Use `text` for the scene at `path`, as an edit would leave it.
    pub fn set_scene(&mut self, path: &Path, text: String) {
        self.scenes.insert(path.to_owned(), text);
    }

    /// A loaded scene, for following scene links without reading the disk again.
    /// The UUID of every loaded scene, for following exits.
    pub fn scene_directory(&self) -> Result<crate::scene_links::SceneDirectory, LinkError> {
        crate::scene_links::SceneDirectory::from_texts(
            self.scenes
                .iter()
                .map(|(path, text)| (path.as_path(), text.as_str())),
        )
    }

    pub fn linked_scene(&self, path: &Path) -> Result<SceneFile, LinkError> {
        let text = self.scenes.get(path).ok_or_else(|| LinkError::Read {
            path: path.to_owned(),
            source: std::io::Error::new(std::io::ErrorKind::NotFound, "not a loadable scene"),
        })?;
        let scene = Scene::from_json(text).map_err(|source| LinkError::Parse {
            path: path.to_owned(),
            source,
        })?;
        Ok(SceneFile {
            scene,
            text: text.clone(),
        })
    }

    /// The text of a file this search loaded.
    pub fn text(&self, path: &Path) -> Option<&str> {
        if path == Path::new(MANIFEST_FILE) {
            return Some(&self.manifest);
        }
        if path == Path::new(crate::materials::MATERIALS_FILE) {
            return self.materials.as_deref();
        }
        [&self.scenes, &self.playtests, &self.data]
            .into_iter()
            .find_map(|files| files.get(path))
            .map(String::as_str)
    }

    /// Replace a loaded file's text.
    pub fn set_text(&mut self, path: &Path, text: String) {
        if path == Path::new(MANIFEST_FILE) {
            self.manifest = text;
        } else if path == Path::new(crate::materials::MATERIALS_FILE) {
            self.materials = Some(text);
        } else if let Some(slot) = [&mut self.scenes, &mut self.playtests, &mut self.data]
            .into_iter()
            .find_map(|files| files.get_mut(path))
        {
            *slot = text;
        }
    }
}

fn read(root: &Path, path: &Path) -> Result<String, String> {
    let resolved =
        resolve_project_path(root, path).map_err(|error| ErrorChain(&error).to_string())?;
    std::fs::read_to_string(&resolved)
        .map_err(|error| format!("could not read: {}", ErrorChain(&error)))
}

/// JSON files directly inside a registered data folder. A missing folder holds none.
fn json_files(root: &Path, folder: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = match std::fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("could not list: {}", ErrorChain(&error))),
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("could not list: {}", ErrorChain(&error)))?;
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && entry.path().extension().is_some_and(|ext| ext == "json") {
            files.push(folder.join(entry.file_name()));
        }
    }
    files.sort();
    Ok(files)
}

/// JSON files in a scene folder. Subfolders are listed too, except at the project root.
fn scene_candidates(root: &Path, folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        let entries = match std::fs::read_dir(root.join(&folder)) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(format!("could not list: {}", ErrorChain(&error))),
        };
        for entry in entries {
            let entry = entry.map_err(|error| format!("could not list: {}", ErrorChain(&error)))?;
            let kind = entry
                .file_type()
                .map_err(|error| format!("could not list: {}", ErrorChain(&error)))?;
            let path = folder.join(entry.file_name());
            if kind.is_dir() && !folder.as_os_str().is_empty() {
                pending.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "json") {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

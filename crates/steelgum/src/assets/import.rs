//! Importing an asset: copy a model with the files it names, a set of PBR
//! texture maps, or an audio file into the project's assets folder, check
//! that the copy loads, and record its provenance.
//!
//! `steelgum_import_asset`, `steelgum --import-asset`, the `assets.import`
//! editor command and the Assets panel all call [`import_asset`]. Nothing is
//! written until the source is checked, an existing file is never replaced,
//! and a copy that fails its check is removed again.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::Serialize;

use super::provenance::record;
use super::{AssetError, AssetType, TextureRole, directory, io_error};
use crate::identity::Uuid;
use crate::identity::files::Provenance;
use steelgum_platform::error_chain::ErrorChain;

/// The files to import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportSource {
    /// One model, texture or audio file, by its type's extension.
    File(PathBuf),
    /// PNG maps of one surface, by role.
    TextureSet(BTreeMap<TextureRole, PathBuf>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportRequest {
    pub source: ImportSource,
    /// The folder inside the assets folder that receives the files; empty
    /// for the assets folder itself.
    pub folder: PathBuf,
    pub provenance: Provenance,
}

/// What an import copied and found, with `M` the model report.
#[derive(Debug, Serialize)]
pub struct ImportReport<M> {
    pub asset_type: AssetType,
    /// Every copied file, project-relative.
    pub files: Vec<ImportedFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<M>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<TextureReport>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioReport>,
    /// The provenance recorded for every copied file.
    pub provenance: Provenance,
}

#[derive(Debug, Serialize)]
pub struct ImportedFile {
    pub path: PathBuf,
    pub bytes: u64,
    /// The UUID its `.uid` sidecar gives it.
    pub uuid: Uuid,
}

#[derive(Debug, Serialize)]
pub struct TextureReport {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<TextureRole>,
    pub path: PathBuf,
    /// Width and height in pixels.
    pub size: [u32; 2],
}

#[derive(Debug, Serialize)]
pub struct AudioReport {
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub float: bool,
    pub seconds: f64,
}

/// One file to copy: its source and its path below the target folder.
struct Copy {
    source: PathBuf,
    relative: PathBuf,
    role: Option<TextureRole>,
}

/// What a model check found: its report, and the files beside the model
/// that it names (buffers and images), relative to the model's folder.
pub struct ModelCheck<M> {
    pub report: M,
    pub files: Vec<PathBuf>,
}

/// Import `request` into the project at `root`. `check_model` loads a
/// model file and reports on it, or says why it does not load; it runs on
/// the source before anything is copied and on the copy afterwards.
pub fn import_asset<M>(
    root: &Path,
    request: &ImportRequest,
    check_model: impl Fn(&Path) -> Result<ModelCheck<M>, String>,
) -> Result<ImportReport<M>, AssetError> {
    request
        .provenance
        .check()
        .map_err(|error| AssetError::Invalid(ErrorChain(&error).to_string()))?;
    let (asset_type, copies) = plan(&request.source, &check_model)?;
    check_source(asset_type, &copies)?;
    let project = root
        .canonicalize()
        .map_err(io_error("open the project folder"))?;
    let mut written = Written::default();
    let target = target_folder(root, &request.folder, &mut written.folders)?;
    for copy in &copies {
        let destination = target.join(&copy.relative);
        if fs::symlink_metadata(&destination).is_ok() {
            written.undo();
            return Err(AssetError::Exists(project_relative(
                &project,
                &destination,
            )?));
        }
    }
    let report = copy_and_check(
        &project,
        &target,
        asset_type,
        &copies,
        &check_model,
        &mut written,
    );
    let (model, textures, audio, files) = match report {
        Ok(report) => report,
        Err(error) => {
            written.undo();
            return Err(error);
        }
    };
    let files = files
        .into_iter()
        .map(|(path, bytes)| {
            let uuid = record(&project, &path, &request.provenance)?;
            Ok(ImportedFile { path, bytes, uuid })
        })
        .collect::<Result<_, AssetError>>()?;
    Ok(ImportReport {
        asset_type,
        files,
        model,
        textures,
        audio,
        provenance: request.provenance.clone(),
    })
}

/// The asset type and the files to copy. A model is checked here, because
/// its check names the files it needs beside it.
fn plan<M>(
    source: &ImportSource,
    check_model: &impl Fn(&Path) -> Result<ModelCheck<M>, String>,
) -> Result<(AssetType, Vec<Copy>), AssetError> {
    match source {
        ImportSource::File(path) => {
            source_file(path)?;
            let asset_type = AssetType::of(path).ok_or_else(|| {
                AssetError::Invalid(format!(
                    "{} is not a type Steelgum imports: use a .glb or .gltf model, a .png texture or a .wav sound.",
                    path.display()
                ))
            })?;
            let folder = path.parent().unwrap_or(Path::new(""));
            let relatives = match asset_type {
                AssetType::Model => {
                    let checked = check_model(path).map_err(|reason| broken(path, reason))?;
                    let mut files = vec![file_name(path)?];
                    for file in checked.files {
                        if !beside(&file) {
                            return Err(broken(
                                path,
                                format!(
                                    "it names {}; an imported model may only name files in its own folder or below it",
                                    file.display()
                                ),
                            ));
                        }
                        if !files.contains(&file) {
                            files.push(file);
                        }
                    }
                    files
                }
                AssetType::Texture | AssetType::Audio => vec![file_name(path)?],
            };
            let copies = relatives
                .into_iter()
                .map(|relative| {
                    let source = folder.join(&relative);
                    source_file(&source)?;
                    Ok(Copy {
                        source,
                        relative,
                        role: None,
                    })
                })
                .collect::<Result<_, AssetError>>()?;
            Ok((asset_type, copies))
        }
        ImportSource::TextureSet(maps) => {
            if maps.is_empty() {
                return Err(AssetError::Invalid(
                    "A texture set needs at least one map: base_color, normal or orm.".into(),
                ));
            }
            let mut copies: Vec<Copy> = Vec::new();
            for (role, path) in maps {
                source_file(path)?;
                if AssetType::of(path) != Some(AssetType::Texture) {
                    return Err(AssetError::Invalid(format!(
                        "{} is not a .png file; texture maps are 8-bit PNG.",
                        path.display()
                    )));
                }
                let relative = file_name(path)?;
                if copies.iter().any(|copy| copy.relative == relative) {
                    return Err(AssetError::Invalid(format!(
                        "Two maps of the set are named {}.",
                        relative.display()
                    )));
                }
                copies.push(Copy {
                    source: path.clone(),
                    relative,
                    role: Some(*role),
                });
            }
            Ok((AssetType::Texture, copies))
        }
    }
}

fn source_file(path: &Path) -> Result<(), AssetError> {
    let metadata = fs::metadata(path).map_err(io_error(format!("read {}", path.display())))?;
    if !metadata.is_file() {
        return Err(AssetError::Invalid(format!(
            "{} is not a file.",
            path.display()
        )));
    }
    Ok(())
}

fn file_name(path: &Path) -> Result<PathBuf, AssetError> {
    let name = path
        .file_name()
        .ok_or_else(|| AssetError::Invalid(format!("{} has no file name.", path.display())))?;
    if name.to_string_lossy().starts_with('.') {
        return Err(AssetError::Invalid(format!(
            "{} is hidden: choose a file with a visible name.",
            path.display()
        )));
    }
    Ok(PathBuf::from(name))
}

/// Whether a file a model names stays in the model's folder or below it.
fn beside(file: &Path) -> bool {
    file.components().next().is_some()
        && file
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn broken(path: &Path, reason: String) -> AssetError {
    AssetError::Broken {
        path: path.to_owned(),
        reason,
    }
}

/// Refuse a broken texture or sound before the project changes; [`plan`]
/// already checked a model.
fn check_source(asset_type: AssetType, copies: &[Copy]) -> Result<(), AssetError> {
    match asset_type {
        AssetType::Model => {}
        AssetType::Texture => {
            for copy in copies {
                texture_size(&copy.source)?;
            }
        }
        AssetType::Audio => {
            audio_report(&copies[0].source)?;
        }
    }
    Ok(())
}

fn texture_size(path: &Path) -> Result<[u32; 2], AssetError> {
    crate::materials::png_size(path).map_err(|reason| broken(path, reason))
}

fn audio_report(path: &Path) -> Result<AudioReport, AssetError> {
    let bytes = fs::read(path).map_err(io_error(format!("read {}", path.display())))?;
    let info = crate::audio::wav::inspect(&bytes).map_err(|reason| broken(path, reason))?;
    Ok(AudioReport {
        channels: info.channels,
        sample_rate: info.sample_rate,
        bits_per_sample: info.bits_per_sample,
        float: info.float,
        seconds: info.seconds,
    })
}

/// The folder `folder` inside the assets folder, created when missing and
/// recorded in `created`. Each folder on the way must stay inside the
/// project.
fn target_folder(
    root: &Path,
    folder: &Path,
    created: &mut Vec<PathBuf>,
) -> Result<PathBuf, AssetError> {
    if !folder.as_os_str().is_empty() {
        crate::project::validate_relative(folder)?;
    }
    let assets = directory(root)?
        .canonicalize()
        .map_err(io_error("open the assets folder"))?;
    create_inside(&assets, folder, created)
}

/// Create each folder of `relative` below `base`, recording the ones it
/// made in `created`, and return the canonical result.
fn create_inside(
    base: &Path,
    relative: &Path,
    created: &mut Vec<PathBuf>,
) -> Result<PathBuf, AssetError> {
    let mut folder = base.to_owned();
    for component in relative.components() {
        folder.push(component);
        match fs::create_dir(&folder) {
            Ok(()) => created.push(folder.clone()),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(io_error(format!("create {}", folder.display()))(error)),
        }
        folder = folder
            .canonicalize()
            .map_err(io_error(format!("open {}", folder.display())))?;
        if !folder.starts_with(base) {
            return Err(AssetError::Invalid(format!(
                "{} resolves outside the assets folder.",
                relative.display()
            )));
        }
    }
    Ok(folder)
}

fn project_relative(project: &Path, path: &Path) -> Result<PathBuf, AssetError> {
    path.strip_prefix(project)
        .map(Path::to_owned)
        .map_err(|_| AssetError::Invalid(format!("{} is outside the project.", path.display())))
}

/// The files and folders an import created, removed again when it fails.
#[derive(Default)]
struct Written {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Written {
    /// Remove what the import wrote. A file that cannot be removed is
    /// logged: the import has already failed with its own error.
    fn undo(self) {
        for file in self.files.iter().rev() {
            if let Err(error) = fs::remove_file(file) {
                steelgum_platform::log::warn(format!(
                    "A failed import left {} behind: {}",
                    file.display(),
                    ErrorChain(&error)
                ));
            }
        }
        for folder in self.folders.iter().rev() {
            // Only an empty folder goes; one another writer filled stays.
            if let Err(error) = fs::remove_dir(folder)
                && error.kind() != io::ErrorKind::DirectoryNotEmpty
            {
                steelgum_platform::log::warn(format!(
                    "A failed import left the folder {} behind: {}",
                    folder.display(),
                    ErrorChain(&error)
                ));
            }
        }
    }
}

type Copied<M> = (
    Option<M>,
    Vec<TextureReport>,
    Option<AudioReport>,
    // Each copied file, project-relative, with its size in bytes.
    Vec<(PathBuf, u64)>,
);

fn copy_and_check<M>(
    project: &Path,
    target: &Path,
    asset_type: AssetType,
    copies: &[Copy],
    check_model: &impl Fn(&Path) -> Result<ModelCheck<M>, String>,
    written: &mut Written,
) -> Result<Copied<M>, AssetError> {
    let mut files = Vec::new();
    for copy in copies {
        let folder = match copy.relative.parent() {
            Some(parent) => create_inside(target, parent, &mut written.folders)?,
            None => target.to_owned(),
        };
        let name = copy.relative.file_name().ok_or_else(|| {
            AssetError::Invalid(format!("{} has no file name.", copy.relative.display()))
        })?;
        let destination = folder.join(name);
        let reader = fs::File::open(&copy.source)
            .map_err(io_error(format!("read {}", copy.source.display())))?;
        let created = crate::file_edit::create_new(&destination, reader)
            .map_err(io_error(format!("copy {}", copy.source.display())))?;
        let relative = project_relative(project, &destination)?;
        if !created {
            return Err(AssetError::Exists(relative));
        }
        written.files.push(destination.clone());
        let bytes = fs::metadata(&destination)
            .map_err(io_error(format!("read {}", relative.display())))?
            .len();
        files.push((relative, bytes));
    }
    let copied = |index: usize| target.join(&copies[index].relative);
    let (mut model, mut textures, mut audio) = (None, Vec::new(), None);
    match asset_type {
        AssetType::Model => {
            let path = copied(0);
            let checked = check_model(&path).map_err(|reason| broken(&files[0].0, reason))?;
            model = Some(checked.report);
        }
        AssetType::Texture => {
            for (index, copy) in copies.iter().enumerate() {
                textures.push(TextureReport {
                    role: copy.role,
                    path: files[index].0.clone(),
                    size: texture_size(&copied(index))?,
                });
            }
        }
        AssetType::Audio => audio = Some(audio_report(&copied(0))?),
    }
    Ok((model, textures, audio, files))
}

#[cfg(test)]
#[path = "import_tests.rs"]
mod tests;

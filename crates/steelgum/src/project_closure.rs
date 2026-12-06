//! Copy a project's playable closure into another folder, for tests that
//! play a project without its game code, build output or unused files.
//!
//! The closure is what the reference owner ([`crate::references`]) reads
//! and names: `steelgum.json`, every scene, `materials.json`, every
//! playtest route and declared data document, and every file those name,
//! such as bound models, textures, schemas and sound clips. Files a data
//! document names come from its kind ([`crate::kinds::EngineKind::named_files`]),
//! so this module keeps no list of its own.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::documents::{self, DocumentError};
use crate::kinds::{self, FileBase, KindContext, KindError, NamedFiles};
use crate::project::{ProjectError, ProjectManifest, resolve_project_path};
use crate::references::{IdKind, Problem, RefKind, ReferenceError, scan_project_files};

/// Why a project's closure could not be copied.
#[derive(Debug, Error)]
pub enum ClosureError {
    #[error("could not read the project")]
    Scan(#[source] Box<ReferenceError>),
    #[error("could not list the project's data documents")]
    Documents(#[source] Box<DocumentError>),
    #[error("the project has files Steelgum cannot read: {}", problem_list(.0))]
    Unreadable(Vec<Problem>),
    #[error("{} is missing; {referrer} names it at {pointer:?}", path.display(), referrer = referrer.display())]
    Missing {
        path: PathBuf,
        referrer: PathBuf,
        pointer: String,
    },
    #[error("{} names {} at {pointer:?} inside the assets folder, but steelgum.json names no assets folder", referrer.display(), path.display())]
    NoAssetsFolder {
        path: PathBuf,
        referrer: PathBuf,
        pointer: String,
    },
    #[error("{} is not a valid document", path.display())]
    Document {
        path: PathBuf,
        source: Box<KindError>,
    },
    #[error("{} is not an empty folder", .0.display())]
    NotEmpty(PathBuf),
    #[error("could not copy {}", path.display())]
    Copy {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{} is outside the project", path.display())]
    Path {
        path: PathBuf,
        source: Box<ProjectError>,
    },
}

// The sources are boxed to keep the error small to return.
impl From<ReferenceError> for ClosureError {
    fn from(error: ReferenceError) -> Self {
        Self::Scan(Box::new(error))
    }
}

impl From<DocumentError> for ClosureError {
    fn from(error: DocumentError) -> Self {
        Self::Documents(Box::new(error))
    }
}

fn problem_list(problems: &[Problem]) -> String {
    let lines: Vec<String> = problems
        .iter()
        .map(|problem| format!("{}: {}", problem.file.display(), problem.message))
        .collect();
    lines.join("; ")
}

/// Copy the playable closure of the project at `root` into `destination`,
/// which must be missing or an empty folder. Returns the project-relative
/// files copied, sorted. A file the closure names that does not exist is an
/// error naming the file that names it, and nothing is copied.
pub fn copy_closure(root: &Path, destination: &Path) -> Result<Vec<PathBuf>, ClosureError> {
    let files = closure(root)?;
    if destination.exists() && !is_empty_folder(destination) {
        return Err(ClosureError::NotEmpty(destination.to_owned()));
    }
    for path in &files {
        let source = resolve_project_path(root, path).map_err(|source| ClosureError::Path {
            path: path.clone(),
            source: Box::new(source),
        })?;
        let target = destination.join(path);
        let copy = |source_error| ClosureError::Copy {
            path: path.clone(),
            source: source_error,
        };
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(copy)?;
        }
        std::fs::copy(&source, &target).map_err(copy)?;
    }
    Ok(files.into_iter().collect())
}

fn is_empty_folder(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
}

/// The project-relative files in the closure.
type Closure = BTreeSet<PathBuf>;

fn closure(root: &Path) -> Result<Closure, ClosureError> {
    let (scan, read) = scan_project_files(root)?;
    if !scan.problems.is_empty() {
        return Err(ClosureError::Unreadable(scan.problems));
    }
    let mut files: Closure = read.into_iter().collect();
    for reference in &scan.references {
        let names_file = matches!(reference.target, Some(IdKind::Asset | IdKind::Scene));
        // A data document `folder` names a folder; the scan read its documents.
        let folder =
            reference.kind == RefKind::DataDocumentFile && reference.pointer.ends_with("/folder");
        if reference.kind.is_definition() || !names_file || folder {
            continue;
        }
        add(
            root,
            &mut files,
            PathBuf::from(&reference.id),
            &reference.file,
            &reference.pointer,
        )?;
    }
    add_document_files(root, &mut files)?;
    Ok(files)
}

/// The files each registered data document names, by its kind.
fn add_document_files(root: &Path, files: &mut Closure) -> Result<(), ClosureError> {
    let engine = kinds::engine().map_err(DocumentError::from)?;
    let assets = ProjectManifest::discover(root)
        .map_err(DocumentError::from)?
        .and_then(|manifest| manifest.assets);
    for (document, kind_id) in documents::registered(root)? {
        // An optional fixed document, such as `materials.json`, may be absent.
        // A declared one that is missing was reported by the scan above.
        let Some(kind) = engine.get(&kind_id) else {
            continue;
        };
        if !root.join(&document).is_file() {
            continue;
        }
        let invalid = |source| ClosureError::Document {
            path: document.clone(),
            source: Box::new(source),
        };
        let value = read_json(root, &document)?;
        let context = KindContext {
            root,
            document: &document,
            named_files: NamedFiles::Skip,
        };
        for named in kind.named_files(value, &context).map_err(invalid)? {
            let path = match (named.base, &assets) {
                (FileBase::Project, _) => named.path,
                (FileBase::Assets, Some(folder)) => folder.join(&named.path),
                (FileBase::Assets, None) => {
                    return Err(ClosureError::NoAssetsFolder {
                        path: named.path,
                        referrer: document,
                        pointer: named.pointer,
                    });
                }
            };
            add(root, files, path, &document, &named.pointer)?;
        }
    }
    Ok(())
}

fn read_json(root: &Path, document: &Path) -> Result<serde_json::Value, ClosureError> {
    let path = resolve_project_path(root, document).map_err(|source| ClosureError::Path {
        path: document.to_owned(),
        source: Box::new(source),
    })?;
    let text = std::fs::read_to_string(&path).map_err(|source| DocumentError::Io {
        path: document.to_owned(),
        source,
    })?;
    let value = serde_json::from_str(&text).map_err(|source| DocumentError::Json {
        path: document.to_owned(),
        source,
    })?;
    Ok(value)
}

fn add(
    root: &Path,
    files: &mut Closure,
    path: PathBuf,
    referrer: &Path,
    pointer: &str,
) -> Result<(), ClosureError> {
    let missing = || ClosureError::Missing {
        path: path.clone(),
        referrer: referrer.to_owned(),
        pointer: pointer.to_owned(),
    };
    match resolve_project_path(root, &path) {
        Ok(resolved) if resolved.is_file() => {}
        Ok(_) => return Err(missing()),
        Err(ProjectError::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Err(missing());
        }
        Err(source) => {
            return Err(ClosureError::Path {
                path,
                source: Box::new(source),
            });
        }
    }
    files.insert(path);
    Ok(())
}

#[cfg(test)]
#[path = "project_closure_tests.rs"]
mod tests;

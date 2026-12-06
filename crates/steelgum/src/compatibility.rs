//! Check that a game project loads with this engine.
//!
//! The check reads `steelgum.json`, `materials.json`, every scene, every
//! playtest route and every registered data document, and reports each
//! problem with its file, the JSON Pointer of the field and the reason. A file
//! written for a newer engine is reported as such, with each field this
//! engine does not know named on its own. A referenced file whose `.uid`
//! sidecar records no provenance is a warning. The same report backs
//! `steelgum_validate` and `cargo dev verify-game`.
//!
//! Data documents are checked against the game's schemas. Their check
//! commands are game code, which the game's own tests cover, so this
//! read-only check does not run them.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::materials::{LIBRARY_VERSION, MATERIALS_FILE, MaterialLibrary};
use crate::project::{MANIFEST_FILE, PROJECT_VERSION, ProjectManifest};
use steelgum_platform::error_chain::ErrorChain;

mod field_path;
mod files;
mod provenance;
mod scenes;
#[cfg(test)]
mod tests;

use field_path::{FieldProblem, field_problems, locate};

/// What went wrong, so agents and CI can group problems without parsing text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The file could not be read.
    Unreadable,
    /// The file is not valid JSON.
    Syntax,
    /// A field this engine does not support, usually from a newer Steelgum.
    UnknownField,
    /// An enum value this engine does not support, such as a new behavior kind.
    UnknownValue,
    /// The file's version is newer than this engine reads.
    NewerVersion,
    /// The file's version was never valid.
    UnsupportedVersion,
    /// The file's version, or its missing header, is older than this
    /// engine reads. The upgrade command raises it.
    OlderVersion,
    /// A value breaks one of Steelgum's rules.
    Invalid,
    /// A reference to another object, scene or material does not resolve.
    Reference,
    /// A registered document does not match the game's schema.
    Schema,
    /// A registered document does not exist yet.
    Missing,
    /// Two rendered boxes share a face on one plane and can flicker.
    CoplanarFaces,
    /// A referenced file's sidecar records no provenance. A warning.
    NoProvenance,
}

/// One problem in one file.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Problem {
    /// The project-relative file.
    pub file: PathBuf,
    /// The JSON Pointer of the field, or empty for the whole file.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub field: String,
    pub kind: ProblemKind,
    pub message: String,
    /// Object IDs the problem involves, for warnings about object pairs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub objects: Vec<String>,
}

impl Problem {
    fn new(file: impl Into<PathBuf>, kind: ProblemKind, message: impl Into<String>) -> Self {
        Self {
            file: file.into(),
            field: String::new(),
            kind,
            message: message.into(),
            objects: Vec::new(),
        }
    }

    fn at(mut self, field: impl Into<String>) -> Self {
        self.field = field.into();
        self
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.file.display())?;
        if !self.field.is_empty() {
            write!(formatter, " {}", self.field)?;
        }
        write!(formatter, ": {}", self.message)
    }
}

/// The file versions this engine reads.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct EngineSupport {
    pub steelgum: &'static str,
    pub project_version: u32,
    pub scene_version: u32,
    pub materials_version: u32,
}

impl EngineSupport {
    pub fn current() -> Self {
        Self {
            steelgum: env!("CARGO_PKG_VERSION"),
            project_version: PROJECT_VERSION,
            scene_version: crate::SCENE_VERSION,
            materials_version: LIBRARY_VERSION,
        }
    }
}

/// The result of checking one project folder.
#[derive(Debug, Serialize)]
pub struct CompatibilityReport {
    /// True when there are no errors. Warnings do not affect it.
    pub valid: bool,
    pub engine: EngineSupport,
    /// Project-relative files that were read.
    pub checked: Vec<PathBuf>,
    pub errors: Vec<Problem>,
    pub warnings: Vec<Problem>,
}

impl CompatibilityReport {
    fn error(&mut self, problem: Problem) {
        self.errors.push(problem);
    }

    /// Record serde problems for a file and return whether there were none.
    fn fields(&mut self, file: &Path, problems: Vec<FieldProblem>) -> bool {
        let clean = problems.is_empty();
        for problem in problems {
            self.error(Problem::new(file, problem.kind, problem.message).at(problem.pointer));
        }
        clean
    }
}

/// Check every authored file in the project at `root`.
pub fn check_project(root: &Path) -> CompatibilityReport {
    let mut report = CompatibilityReport {
        valid: false,
        engine: EngineSupport::current(),
        checked: Vec::new(),
        errors: Vec::new(),
        warnings: Vec::new(),
    };
    let (manifest, start) = check_manifest(root, &mut report);
    let materials = check_materials(root, &mut report);
    scenes::check(
        root,
        manifest.as_ref(),
        start.as_deref(),
        materials.as_ref(),
        &mut report,
    );
    if let Some(manifest) = &manifest {
        files::check_documents(root, manifest, &mut report);
        provenance::check(root, &mut report);
    }
    report.valid = report.errors.is_empty();
    report
}

/// Read a project JSON file, or record why it is unreadable or not JSON.
fn read_json(
    root: &Path,
    file: &Path,
    report: &mut CompatibilityReport,
) -> Option<(String, Value)> {
    let read = crate::project::resolve_project_path(root, file)
        .map_err(|error| ErrorChain(&error).to_string())
        .and_then(|path| {
            std::fs::read_to_string(path).map_err(|error| ErrorChain(&error).to_string())
        });
    let text = match read {
        Ok(text) => text,
        Err(reason) => {
            report.error(Problem::new(
                file,
                ProblemKind::Unreadable,
                format!("could not read the file: {reason}"),
            ));
            return None;
        }
    };
    report.checked.push(file.to_owned());
    match crate::json_text::parse_value(text.as_bytes()) {
        Ok(value) => Some((text, value)),
        Err(error) => {
            let (pointer, message) = locate(&text, &error);
            report.error(
                Problem::new(
                    file,
                    ProblemKind::Syntax,
                    format!(
                        "{message} (line {}, column {})",
                        error.line(),
                        error.column()
                    ),
                )
                .at(pointer),
            );
            None
        }
    }
}

/// Report a version this engine cannot read. Returns false when it cannot.
fn check_version(
    file: &Path,
    value: &Value,
    what: &str,
    supported: u32,
    report: &mut CompatibilityReport,
) -> bool {
    let Some(version) = value.get("version").and_then(Value::as_u64) else {
        // A missing or mistyped version is reported by deserialization.
        return true;
    };
    let problem = if version > u64::from(supported) {
        Problem::new(
            file,
            ProblemKind::NewerVersion,
            format!(
                "needs a newer Steelgum: {what} version {version}, this engine supports up to {supported}"
            ),
        )
    } else if version == 0 {
        Problem::new(
            file,
            ProblemKind::UnsupportedVersion,
            format!("{what} version 0 does not exist; versions start at 1"),
        )
    } else {
        return true;
    };
    report.error(problem.at("/version"));
    false
}

/// Report a file of an engine kind that is older than its current version,
/// or lacks the header. Newer versions are reported by [`check_version`].
fn check_header<T: crate::kinds::EngineKind>(
    file: &Path,
    value: &Value,
    report: &mut CompatibilityReport,
) -> bool {
    let kind = match crate::kinds::engine_kind::<T>() {
        Ok(kind) => kind,
        Err(error) => {
            report.error(Problem::new(
                file,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
            return false;
        }
    };
    let Err(error) = kind.require_current(value) else {
        return true;
    };
    for problem in error.problems {
        report.error(
            Problem::new(file, ProblemKind::OlderVersion, problem.message).at(problem.pointer),
        );
    }
    false
}

/// Check `steelgum.json`. Returns the manifest when it loads, and the
/// starting scene path when one can be read even from an invalid manifest.
fn check_manifest(
    root: &Path,
    report: &mut CompatibilityReport,
) -> (Option<ProjectManifest>, Option<PathBuf>) {
    let file = Path::new(MANIFEST_FILE);
    if !root.join(file).exists() {
        report.error(Problem::new(
            file,
            ProblemKind::Missing,
            "the folder has no steelgum.json, so it is not a Steelgum project",
        ));
        return (None, None);
    }
    let Some((text, value)) = read_json(root, file, report) else {
        return (None, None);
    };
    let start = value
        .get("scene")
        .and_then(Value::as_str)
        .map(PathBuf::from);
    let version_ok = check_version(file, &value, "project", PROJECT_VERSION, report)
        && check_header::<ProjectManifest>(file, &value, report);
    let fields = field_problems(&text, |text| {
        serde_json::from_str::<ProjectManifest>(text).map(drop)
    });
    if !report.fields(file, fields) || !version_ok {
        return (None, start);
    }
    match ProjectManifest::parse(&root.join(file), text.as_bytes()) {
        Ok(manifest) => (Some(manifest), start),
        Err(error) => {
            report.error(Problem::new(
                file,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
            (None, start)
        }
    }
}

/// Check `materials.json`. `None` means the library could not load, so scenes
/// skip their material references rather than report each one again.
fn check_materials(
    root: &Path,
    report: &mut CompatibilityReport,
) -> Option<Option<MaterialLibrary>> {
    let file = Path::new(MATERIALS_FILE);
    if !root.join(file).exists() {
        return Some(None);
    }
    let (text, value) = read_json(root, file, report)?;
    let version_ok = check_version(file, &value, "material library", LIBRARY_VERSION, report);
    let fields = field_problems(&text, |text| {
        serde_json::from_str::<MaterialLibrary>(text).map(drop)
    });
    if !report.fields(file, fields) || !version_ok {
        return None;
    }
    match MaterialLibrary::load(root) {
        Ok(library) => Some(library),
        Err(error) => {
            report.error(Problem::new(
                file,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
            None
        }
    }
}

//! One recipe run: plan, start Blender, check its outputs, publish them,
//! and keep the log and previews.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use steelgum::dependencies::{self, DependencyId};
use steelgum::file_edit::{self, Publication};
use steelgum::job::{JobControl, StopReason};
use steelgum::recipe::exchange::{self, Job, Outcome, PreviewImage};

use crate::process::{Ended, run_blender};
use crate::{Capture, Plan, Report, Request, RunError, WrittenOutput, outputs, plan, scripts};

/// How many log lines an error shows; the full log is in the run folder.
const TAIL_LINES: usize = 30;

/// Run a recipe and publish its outputs. Cancel through `control`.
pub fn run(request: &Request<'_>, control: &JobControl) -> Result<Report, RunError> {
    let started = Instant::now();
    let plan = plan(request.root, request.recipe, request.overwrite)?;
    let blender = dependencies::locate(DependencyId::Blender, request.dependencies)
        .map_err(|error| RunError::Locate(Box::new(error)))?;
    let work = tempfile::Builder::new()
        .prefix("steelgum-recipe-")
        .tempdir()
        .map_err(RunError::Work)?;
    let (job_path, staged) = write_job(request.root, &plan, work.path())?;
    let entry = scripts::write(work.path()).map_err(RunError::Work)?;
    control.limit(Duration::from_secs(u64::from(plan.timeout_seconds)));
    control.record(format!(
        "Running {} ({}) in Blender {}",
        plan.recipe.display(),
        plan.step,
        blender.version
    ));
    let (ended, log) =
        run_blender(&blender, &entry, &job_path, work.path(), control).map_err(|source| {
            RunError::Start {
                path: blender.path.clone(),
                source,
            }
        })?;
    let run_folder = keep_log(request.runs, request.recipe, &log)?;
    let log_path = run_folder.join("blender.log");
    let tail = || tail(&log);
    let status = match ended {
        Ended::Stopped(StopReason::Cancelled) => return Err(RunError::Cancelled),
        Ended::Stopped(StopReason::TimedOut) => {
            return Err(RunError::TimedOut {
                seconds: plan.timeout_seconds,
                log: log_path,
                tail: tail(),
            });
        }
        Ended::Exited(status) => status,
    };
    let result_path = work.path().join("result.json");
    let text = match std::fs::read_to_string(&result_path) {
        Ok(text) => text,
        Err(_) => {
            return Err(RunError::NoResult {
                status: status.to_string(),
                log: log_path,
                tail: tail(),
            });
        }
    };
    let outcome = exchange::parse_result(&text).map_err(|source| RunError::Result {
        log: log_path.clone(),
        source,
    })?;
    let (written, previews, notes) = match outcome {
        Outcome::Failed { error } => {
            return Err(RunError::StepFailed {
                step: plan.step,
                message: error,
                log: log_path,
                tail: tail(),
            });
        }
        Outcome::Succeeded {
            outputs,
            previews,
            notes,
        } => (outputs, previews, notes),
    };
    let written = check_outputs(&plan, &staged, &written)?;
    publish(request.root, &plan, &staged)?;
    let mut captures = keep_previews(&run_folder, &work.path().join("previews"), &previews)?;
    captures.extend(image_outputs(request.root, &written));
    Ok(Report {
        plan,
        blender,
        written,
        captures,
        notes,
        run_folder,
        seconds: started.elapsed().as_secs_f64(),
    })
}

/// Write the job: every input maps to its project file and every output
/// to a file in the work folder.
fn write_job(
    root: &Path,
    plan: &Plan,
    work: &Path,
) -> Result<(PathBuf, BTreeMap<PathBuf, PathBuf>), RunError> {
    let mut files = BTreeMap::new();
    for input in &plan.inputs {
        let resolved =
            steelgum::project::resolve_project_path(root, &input.path).map_err(|source| {
                RunError::ReadFile {
                    path: input.path.clone(),
                    source: Box::new(source),
                }
            })?;
        files.insert(input.path.to_string_lossy().into_owned(), resolved);
    }
    let staging = work.join("outputs");
    let previews = work.join("previews");
    for folder in [&staging, &previews] {
        std::fs::create_dir(folder).map_err(RunError::Work)?;
    }
    let mut staged = BTreeMap::new();
    for (index, output) in plan.outputs.iter().enumerate() {
        let name = output
            .file
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| RunError::InvalidOutput {
                path: output.file.path.clone(),
                problem: "has no file name".into(),
            })?;
        let file = staging.join(format!("{index}-{name}"));
        files.insert(
            output.file.path.to_string_lossy().into_owned(),
            file.clone(),
        );
        staged.insert(output.file.path.clone(), file);
    }
    let job = Job::new(
        plan.document.clone(),
        files,
        previews,
        work.join("result.json"),
    );
    let path = work.join("job.json");
    let text = serde_json::to_vec_pretty(&job)
        .map_err(|error| RunError::Work(std::io::Error::other(error)))?;
    std::fs::write(&path, text).map_err(RunError::Work)?;
    Ok((path, staged))
}

/// The outputs must be exactly the recipe's, each a valid file.
fn check_outputs(
    plan: &Plan,
    staged: &BTreeMap<PathBuf, PathBuf>,
    reported: &[String],
) -> Result<Vec<WrittenOutput>, RunError> {
    let expected: BTreeSet<String> = plan
        .outputs
        .iter()
        .map(|output| output.file.path.to_string_lossy().into_owned())
        .collect();
    if let Some(extra) = reported.iter().find(|path| !expected.contains(*path)) {
        return Err(RunError::UnexpectedOutput(extra.clone()));
    }
    let mut written = Vec::new();
    for output in &plan.outputs {
        let file = &output.file;
        let reported_it = reported
            .iter()
            .any(|path| Path::new(path) == file.path.as_path());
        let staged = &staged[&file.path];
        if !reported_it || !staged.is_file() {
            return Err(RunError::MissingOutput {
                path: file.path.clone(),
                pointer: file.pointer.clone(),
            });
        }
        let facts = outputs::check(file, staged).map_err(|problem| RunError::InvalidOutput {
            path: file.path.clone(),
            problem,
        })?;
        let bytes = std::fs::metadata(staged).map_err(RunError::Work)?.len();
        written.push(WrittenOutput {
            path: file.path.clone(),
            pointer: file.pointer.clone(),
            action: output.action,
            bytes,
            facts,
        });
    }
    Ok(written)
}

fn publish(root: &Path, plan: &Plan, staged: &BTreeMap<PathBuf, PathBuf>) -> Result<(), RunError> {
    let publications: Vec<Publication<'_>> = plan
        .outputs
        .iter()
        .map(|output| Publication {
            path: &output.file.path,
            source: &staged[&output.file.path],
            replaces: output.previous.as_deref(),
        })
        .collect();
    file_edit::publish_files(root, &publications)?;
    Ok(())
}

/// A new folder for this run under `runs`, holding Blender's full log.
fn keep_log(runs: &Path, recipe: &Path, log: &[String]) -> Result<PathBuf, RunError> {
    let stem = recipe.file_stem().map_or_else(
        || "recipe".to_owned(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let folder = runs.join(format!("{millis}-{stem}"));
    let failed = |source| RunError::RunFolder {
        path: folder.clone(),
        source,
    };
    let mut text = log.join("\n");
    text.push('\n');
    let created = file_edit::create_local_state(&folder.join("blender.log"), text.as_bytes())
        .map_err(failed)?;
    if !created {
        return Err(failed(std::io::ErrorKind::AlreadyExists.into()));
    }
    Ok(folder)
}

/// Copy the step's previews into the run folder, where they outlive the work folder.
fn keep_previews(
    run_folder: &Path,
    rendered: &Path,
    previews: &[PreviewImage],
) -> Result<Vec<Capture>, RunError> {
    let mut captures = Vec::new();
    for preview in previews {
        let name = Path::new(&preview.file);
        let plain = name.components().count() == 1 && name.extension().is_some_and(|e| e == "png");
        let failed = |source| RunError::RunFolder {
            path: run_folder.to_owned(),
            source,
        };
        if !plain {
            return Err(failed(std::io::Error::other(format!(
                "the step named a preview {:?} outside its previews folder",
                preview.file
            ))));
        }
        let source = std::fs::File::open(rendered.join(name)).map_err(failed)?;
        let kept = run_folder.join(format!("preview-{}", preview.file));
        file_edit::create_local_state(&kept, source).map_err(failed)?;
        captures.push(Capture {
            label: preview.label.clone(),
            png_path: kept,
        });
    }
    Ok(captures)
}

/// Image outputs are worth seeing too.
fn image_outputs(root: &Path, written: &[WrittenOutput]) -> Vec<Capture> {
    written
        .iter()
        .filter(|output| matches!(output.facts, crate::OutputFacts::Image { .. }))
        .map(|output| Capture {
            label: output.path.display().to_string(),
            png_path: root.join(&output.path),
        })
        .collect()
}

fn tail(log: &[String]) -> String {
    log[log.len().saturating_sub(TAIL_LINES)..].join("\n")
}

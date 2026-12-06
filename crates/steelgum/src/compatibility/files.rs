//! Playtest routes, the game's own kinds and the data documents a game registers.

use std::path::Path;

use super::{CompatibilityReport, Problem, ProblemKind, field_problems, read_json};
use crate::documents::{self, DocumentError};
use crate::playtest::{self, PlaytestError};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use steelgum_platform::error_chain::ErrorChain;

pub(super) fn check_documents(
    root: &Path,
    manifest: &ProjectManifest,
    report: &mut CompatibilityReport,
) {
    check_routes(root, report);
    if !check_game_kinds(root, manifest, report) || manifest.data_documents.is_empty() {
        return;
    }
    let listed = match documents::list(root) {
        Ok(listed) => listed,
        Err(error) => {
            report.error(Problem::new(
                MANIFEST_FILE,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
            return;
        }
    };
    let engine = match crate::kinds::engine() {
        Ok(engine) => engine,
        Err(error) => {
            report.error(Problem::new(
                MANIFEST_FILE,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            ));
            return;
        }
    };
    for listing in listed {
        let (name, path) = (listing.document, listing.path);
        // Skip the manifest, checked first, engine documents at fixed paths
        // such as materials.json, checked on their own, and files already reported.
        let fixed = engine.fixed(&path).is_some();
        if fixed
            || path == Path::new(MANIFEST_FILE)
            || report.errors.iter().any(|item| item.file == path)
        {
            continue;
        }
        match documents::schema_problems(root, &name) {
            Ok(None) => report.warnings.push(Problem::new(
                &path,
                ProblemKind::Missing,
                "steelgum.json registers this data document, but the file does not exist",
            )),
            Ok(Some(problems)) => {
                if !report.checked.contains(&path) {
                    report.checked.push(path.clone());
                }
                for problem in problems {
                    report.error(
                        Problem::new(&path, ProblemKind::Schema, problem.message)
                            .at(problem.pointer),
                    );
                }
            }
            Err(DocumentError::Json { path, source }) => {
                report.error(Problem::new(
                    path,
                    ProblemKind::Syntax,
                    ErrorChain(&source).to_string(),
                ));
            }
            Err(error) => report.error(Problem::new(
                path,
                ProblemKind::Invalid,
                ErrorChain(&error).to_string(),
            )),
        }
    }
    check_sound_events(root, report);
}

/// Each game kind registers from its schema and its history folder is
/// complete. Returns whether the kinds registered, so the documents of
/// those kinds can be checked.
fn check_game_kinds(
    root: &Path,
    manifest: &ProjectManifest,
    report: &mut CompatibilityReport,
) -> bool {
    let Some(game) = &manifest.game else {
        return true;
    };
    let registry = match crate::kinds::KindRegistry::project(root, Some(game)) {
        Ok(registry) => registry,
        Err(error) => {
            report.error(
                Problem::new(
                    MANIFEST_FILE,
                    ProblemKind::Invalid,
                    ErrorChain(&error).to_string(),
                )
                .at("/game"),
            );
            return false;
        }
    };
    let schemas = root.join(crate::kinds::history::SCHEMAS_FOLDER);
    for declaration in &game.kinds {
        let Some(kind) = registry.get(&declaration.id) else {
            continue;
        };
        let folder = Path::new(crate::kinds::history::SCHEMAS_FOLDER).join(kind.id());
        for message in crate::kinds::history::check(kind, &schemas) {
            report.error(Problem::new(&folder, ProblemKind::Invalid, message));
        }
    }
    true
}

/// Sound banks that each check on their own may still define one event
/// twice, which stops a game from starting.
fn check_sound_events(root: &Path, report: &mut CompatibilityReport) {
    let Ok(listed) = documents::registered(root) else {
        // The listing error is already reported above.
        return;
    };
    let banks: Vec<_> = listed
        .into_iter()
        .filter(|(_, kind)| kind == crate::audio::SOUND_BANK_KIND.as_str())
        .map(|(path, _)| path)
        .collect();
    let reported = |path: &std::path::PathBuf| report.errors.iter().any(|item| item.file == *path);
    if banks.is_empty() || banks.iter().any(reported) {
        return;
    }
    if let Err(message) = crate::audio::load_banks(root, crate::kinds::NamedFiles::Check) {
        report.error(
            Problem::new(MANIFEST_FILE, ProblemKind::Invalid, message).at("/data_documents"),
        );
    }
}

fn check_routes(root: &Path, report: &mut CompatibilityReport) {
    let routes = match playtest::routes(root) {
        Ok(routes) => routes,
        Err(error) => {
            report.error(Problem::new(
                playtest::ROUTE_DIRECTORY,
                ProblemKind::Unreadable,
                ErrorChain(&error).to_string(),
            ));
            return;
        }
    };
    for route in routes {
        let Some((text, _)) = read_json(root, &route, report) else {
            continue;
        };
        let fields = field_problems(&text, |text| {
            match playtest::validate_route(root, &route, text) {
                Err(PlaytestError::Parse { source, .. }) => Err(source),
                _ => Ok(()),
            }
        });
        if !report.fields(&route, fields) {
            continue;
        }
        if let Err(error) = playtest::validate_route(root, &route, &text) {
            let kind = match error {
                PlaytestError::Links(_) => ProblemKind::Reference,
                _ => ProblemKind::Invalid,
            };
            report.error(Problem::new(&route, kind, ErrorChain(&error).to_string()));
        }
    }
}

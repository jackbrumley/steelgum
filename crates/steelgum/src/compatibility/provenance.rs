//! Referenced project files whose sidecar records no provenance.
//!
//! A file adopted before provenance existed still loads, so a missing
//! provenance is a warning, not an error.

use std::collections::BTreeSet;
use std::path::Path;

use super::{CompatibilityReport, Problem, ProblemKind};
use crate::identity::files::{self, FileIndex};
use crate::identity::index::ProjectIndex;
use crate::project::MANIFEST_FILE;
use crate::references::IdKind;
use steelgum_platform::error_chain::ErrorChain;

pub(super) fn check(root: &Path, report: &mut CompatibilityReport) {
    let identities = match FileIndex::load(root) {
        Ok(identities) => identities,
        Err(error) => return report_once(report, Path::new("."), &error),
    };
    let index = match ProjectIndex::load(root) {
        Ok(index) => index,
        Err(error) => return report_once(report, Path::new(MANIFEST_FILE), &error),
    };
    let referenced: BTreeSet<&Path> = index
        .references()
        .iter()
        .filter(|reference| reference.target == Some(IdKind::Asset))
        .filter_map(|reference| reference.uuid)
        // A UUID no sidecar holds is a dangling reference, which the
        // reference checks report.
        .filter_map(|uuid| identities.path(uuid).ok())
        .collect();
    for file in referenced {
        match files::provenance(root, file) {
            Ok(Some(_)) => {}
            Ok(None) => report.warnings.push(Problem::new(
                files::sidecar_path(file),
                ProblemKind::NoProvenance,
                format!(
                    "{} is referenced, but its sidecar records no provenance: give its source, author, SPDX licence and import date",
                    file.display()
                ),
            )),
            Err(error) => report_once(report, &files::sidecar_path(file), &error),
        }
    }
}

/// Report an error unless an earlier check, such as the material library
/// loading its textures, already reported the same failure.
fn report_once(
    report: &mut CompatibilityReport,
    file: &Path,
    error: &(dyn std::error::Error + 'static),
) {
    let message = ErrorChain(error).to_string();
    if report
        .errors
        .iter()
        .any(|problem| problem.message.contains(&message))
    {
        return;
    }
    report.error(Problem::new(file, ProblemKind::Invalid, message));
}

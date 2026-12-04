//! Readable text for the reference commands. `--json` prints the full data.

use std::fmt::Write as _;
use std::path::PathBuf;

use steelgum::references::{CodeReference, IdKind, Problem, Reference, ReferenceReport, RenamePlan};

pub(super) fn report(report: &ReferenceReport) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{}: {} definition(s), {} reference(s), {} untyped match(es), {} code warning(s)",
        report.id,
        report.definitions.len(),
        report.references.len(),
        report.untyped.len(),
        report.code.len()
    );
    references(&mut out, "Definitions", &report.definitions);
    references(&mut out, "References", &report.references);
    references(
        &mut out,
        "Untyped matches in game data (may not mean this ID)",
        &report.untyped,
    );
    code(&mut out, &report.code);
    problems(&mut out, &report.problems);
    let searched = &report.searched;
    let _ = write!(
        out,
        "\nSearched {} scene(s), {} playtest route(s), {} data document(s), {}materials.json and {} code file(s).",
        searched.scenes.len(),
        searched.playtests.len(),
        searched.data_documents.len(),
        if searched.materials { "" } else { "no " },
        searched.code.len()
    );
    out
}

pub(super) fn plan(plan: &RenamePlan) -> String {
    let mut out = String::new();
    let kind = match plan.kind {
        IdKind::Material => "material",
        _ => "object",
    };
    let place = plan
        .scene
        .as_ref()
        .map(|scene| format!(" in {}", scene.display()))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "{} {kind} {:?} to {:?}{place}: {} file(s).",
        if plan.written {
            "Renamed"
        } else {
            "Dry run: would rename"
        },
        plan.from,
        plan.to,
        plan.files.len()
    );
    for file in &plan.files {
        let _ = writeln!(
            out,
            "\n{}  (sha256 {})",
            file.file.display(),
            file.sha256_before
        );
        for change in &file.changes {
            let what = if change.reference.key { "key " } else { "" };
            let _ = writeln!(
                out,
                "  {}: {what}{:?} → {:?}  ({})",
                change.reference.pointer, change.old, change.new, change.reference.label
            );
        }
    }
    references(
        &mut out,
        "Untyped matches in game data, left unchanged",
        &plan.untyped,
    );
    code(&mut out, &plan.code);
    if !plan.written {
        out.push_str("\nNothing was written. Run again without --dry-run to apply it.");
    }
    out.trim_end().to_owned()
}

fn references(out: &mut String, title: &str, references: &[Reference]) {
    if references.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n{title}:");
    for reference in references {
        let _ = writeln!(
            out,
            "  {} {}  ({}{})",
            reference.file.display(),
            reference.pointer,
            reference.label,
            scenes(&reference.scenes)
        );
    }
}

fn scenes(scenes: &[PathBuf]) -> String {
    if scenes.is_empty() {
        return String::new();
    }
    let names: Vec<_> = scenes
        .iter()
        .map(|scene| scene.display().to_string())
        .collect();
    format!(" in {}", names.join(", "))
}

fn code(out: &mut String, code: &[CodeReference]) {
    if code.is_empty() {
        return;
    }
    let _ = writeln!(
        out,
        "\nCode warnings: game code spells the ID out, and a rename cannot change it. Port this code to Steelgum:"
    );
    for found in code {
        let _ = writeln!(
            out,
            "  {}:{}: {}",
            found.file.display(),
            found.line,
            found.text
        );
    }
}

fn problems(out: &mut String, problems: &[Problem]) {
    if problems.is_empty() {
        return;
    }
    let _ = writeln!(out, "\nNot searched:");
    for problem in problems {
        let _ = writeln!(out, "  {}: {}", problem.file.display(), problem.message);
    }
}

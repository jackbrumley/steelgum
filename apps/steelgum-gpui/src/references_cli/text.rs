//! Readable text for the reference commands. `--json` prints the full data.

use std::path::PathBuf;

use steelgum::identity::Uuid;

use steelgum::references::{
    CodeReference, IdKind, Problem, Reference, ReferenceReport, RenamePlan,
};

pub(super) fn report(report: &ReferenceReport) -> String {
    let mut lines = vec![format!(
        "{}{}: {} definition(s), {} reference(s), {} untyped match(es), {} code warning(s)",
        report.id,
        uuid(report.uuid),
        report.definitions.len(),
        report.references.len(),
        report.untyped.len(),
        report.code.len()
    )];
    references(&mut lines, "Definitions", &report.definitions);
    references(&mut lines, "References", &report.references);
    references(
        &mut lines,
        "Untyped matches in game data (may not mean this ID)",
        &report.untyped,
    );
    code(&mut lines, &report.code);
    problems(&mut lines, &report.problems);
    let searched = &report.searched;
    let materials = if searched.materials { "" } else { "no " };
    lines.push(String::new());
    lines.push(format!(
        "Searched {} scene(s), {} playtest route(s), {} data document(s), {materials}materials.json and {} code file(s).",
        searched.scenes.len(),
        searched.playtests.len(),
        searched.data_documents.len(),
        searched.code.count
    ));
    if let Some(files) = &searched.code.files {
        section(&mut lines, "Code files searched", files, |file| {
            file.display().to_string()
        });
    }
    lines.join("\n")
}

pub(super) fn plan(plan: &RenamePlan) -> String {
    let kind = match plan.kind {
        IdKind::Material => "material",
        _ => "object",
    };
    let place = scenes(&plan.scenes);
    let action = if plan.written {
        "Renamed"
    } else {
        "Dry run: would rename"
    };
    let mut lines = vec![format!(
        "{action} {kind} {:?} to {:?}{place}: {} file(s).",
        plan.from,
        plan.to,
        plan.files.len()
    )];
    section(
        &mut lines,
        "Records, each keeping its UUID",
        &plan.records,
        |record| format!("{}{}", record.file.display(), uuid(record.uuid)),
    );
    for file in &plan.files {
        lines.push(String::new());
        lines.push(format!(
            "{}  (sha256 {})",
            file.file.display(),
            file.sha256_before
        ));
        for change in &file.changes {
            lines.push(format!(
                "  {}: {:?} → {:?}  ({})",
                change.reference.pointer, change.old, change.new, change.reference.label
            ));
        }
    }
    references(
        &mut lines,
        "Untyped matches in game data, left unchanged",
        &plan.untyped,
    );
    code(&mut lines, &plan.code);
    if !plan.written {
        lines.push(String::new());
        lines.push("Nothing was written. Run again without --dry-run to apply it.".into());
    }
    lines.join("\n")
}

/// A titled section, after a blank line, or nothing when `items` is empty.
fn section<T>(lines: &mut Vec<String>, title: &str, items: &[T], line: impl Fn(&T) -> String) {
    if items.is_empty() {
        return;
    }
    lines.push(String::new());
    lines.push(format!("{title}:"));
    lines.extend(items.iter().map(|item| format!("  {}", line(item))));
}

fn references(lines: &mut Vec<String>, title: &str, references: &[Reference]) {
    section(lines, title, references, |reference| {
        format!(
            "{} {}  ({}{}){}",
            reference.file.display(),
            reference.pointer,
            reference.label,
            scenes(&reference.scenes),
            uuid(reference.uuid)
        )
    });
}

/// A record's UUID after its label, or nothing when it has none yet.
fn uuid(uuid: Option<Uuid>) -> String {
    uuid.map_or_else(String::new, |uuid| format!(" [{uuid}]"))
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

fn code(lines: &mut Vec<String>, code: &[CodeReference]) {
    let title = "Code warnings: game code spells the ID out, and a rename cannot change it. Port this code to Steelgum";
    section(lines, title, code, |found| {
        format!("{}:{}: {}", found.file.display(), found.line, found.text)
    });
}

fn problems(lines: &mut Vec<String>, problems: &[Problem]) {
    section(lines, "Not searched", problems, |problem| {
        format!("{}: {}", problem.file.display(), problem.message)
    });
}

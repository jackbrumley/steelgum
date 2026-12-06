//! A kind's committed history: a schema snapshot per version, a fixture
//! pair per migration step, and an example of the current version.
//!
//! The files live in `schemas/<kind id>/` at the repository root:
//!
//! - `v<N>.json`: the JSON Schema of version N, as the registry derived it
//!   when N was current. A snapshot never changes once committed.
//! - `v<N>-to-v<N+1>.before.json` and `.after.json`: a document of version
//!   N and exactly what the step to N+1 makes of it.
//! - `example.json`: a document of the current version.
//!
//! [`check`] compares one registered kind with its folder. A format change
//! without a version bump changes the derived schema, so the snapshot of
//! the current version no longer matches and the check fails. The tests in
//! `kinds/history_tests.rs` run it for every engine kind.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Kind, LabelIndex, MigrationContext, Scope};
use crate::identity::Uuid;
use steelgum_platform::error_chain::ErrorChain;

/// The folder, relative to the repository root, that holds every kind's history.
pub const SCHEMAS_FOLDER: &str = "schemas";
/// The current-version document in a kind's folder.
pub const EXAMPLE_FILE: &str = "example.json";
/// The document path migration steps see when they run on fixtures.
pub const FIXTURE_DOCUMENT: &str = "fixture.json";
/// The project UUID migration steps see when they run on fixtures.
pub const FIXTURE_PROJECT: &str = "01900000-0000-7000-8000-000000000000";
/// The scenes of the fixture project and the object labels each defines,
/// for migration steps that look a label up in its scene, such as a
/// playtest route's or the manifest's.
pub const FIXTURE_SCENES: &[(&str, &[&str])] = &[
    ("scenes/ground.json", &["flag", "gate", "pad", "start"]),
    ("scenes/room.json", &["door", "exit", "goal", "plate"]),
    ("scenes/yard.json", &["arrival", "flag"]),
];
/// Set to `1` to let the history test write a missing snapshot of a
/// kind's current version. It never overwrites a committed snapshot.
pub const WRITE_SNAPSHOTS_VARIABLE: &str = "STEELGUM_WRITE_SCHEMAS";
/// The editor's own kinds: its per-user files and the exchange files it
/// passes to its render processes. The editor registers them, because
/// their Rust types live in `apps/steelgum-gpui`, and its tests run
/// [`check`] on each; its registry must list exactly these, sorted.
pub const EDITOR_KINDS: &[&str] = &[
    "steelgum.agent-activity",
    "steelgum.animation-strip-job",
    "steelgum.editor-layout",
    "steelgum.editor-settings",
    "steelgum.recent-projects",
    "steelgum.render-job",
    "steelgum.render-result",
    "steelgum.review-flags",
];
/// Kinds a script owns, with no Rust type: `steelgum.game-ledger` belongs
/// to `scripts/game_ledger_versions.py`, whose tests run its migration steps.
/// [`check_files`] checks their snapshots, fixtures and example here.
pub const SCRIPT_KINDS: &[&str] = &["steelgum.game-ledger"];

/// The folder of one kind's history.
pub fn kind_folder(schemas: &Path, kind: &str) -> PathBuf {
    schemas.join(kind)
}

/// The schema snapshot of one version.
pub fn snapshot_path(schemas: &Path, kind: &str, version: u32) -> PathBuf {
    kind_folder(schemas, kind).join(format!("v{version}.json"))
}

/// The `before` and `after` fixtures of the step from version `from`.
pub fn step_paths(schemas: &Path, kind: &str, from: u32) -> (PathBuf, PathBuf) {
    let folder = kind_folder(schemas, kind);
    let stem = format!("v{from}-to-v{}", from + 1);
    (
        folder.join(format!("{stem}.before.json")),
        folder.join(format!("{stem}.after.json")),
    )
}

/// Every way a kind's folder disagrees with the registered kind. An empty
/// list means the history is complete and the current schema is unchanged.
pub fn check(kind: &Kind, schemas: &Path) -> Vec<String> {
    if kind.scope() == Scope::Exchange {
        return check_exchange(kind, schemas);
    }
    let mut problems = Vec::new();
    let id = kind.id();
    let current = kind.version();
    let mut snapshots = Vec::new();
    for version in 1..=current {
        match read_json(&snapshot_path(schemas, id, version)) {
            Ok(snapshot) => {
                if let Err(problem) = crate::json_schema::check_schema(&snapshot) {
                    problems.push(format!(
                        "{id} v{version}.json is not a schema Steelgum checks: {problem}"
                    ));
                }
                snapshots.push(Some(snapshot));
            }
            Err(reason) => {
                problems.push(missing_snapshot(id, version, current, &reason));
                snapshots.push(None);
            }
        }
    }
    let newer = snapshot_path(schemas, id, current + 1);
    if newer.exists() {
        problems.push(format!(
            "{} exists, but {id} is at version {current}",
            newer.display()
        ));
    }
    if let Some(Some(snapshot)) = snapshots.last()
        && snapshot != kind.schema()
    {
        problems.push(format!(
            "the schema of {id} version {current} differs from v{current}.json. A format change needs a new version: raise the version, add a migration step with before and after fixtures, and snapshot the new version"
        ));
    }
    let snapshot = |version: u32| snapshots[(version - 1) as usize].as_ref();
    for from in 1..current {
        problems.extend(check_step(
            kind,
            schemas,
            from,
            snapshot(from),
            snapshot(from + 1),
        ));
    }
    problems.extend(check_example(kind, schemas));
    problems
}

/// An exchange kind's folder holds exactly the snapshot of its current
/// version and an example: only that version exists, so there is no older
/// snapshot and no migration fixture.
fn check_exchange(kind: &Kind, schemas: &Path) -> Vec<String> {
    let id = kind.id();
    let current = kind.version();
    let snapshot_name = format!("v{current}.json");
    let mut problems = Vec::new();
    match fs::read_dir(kind_folder(schemas, id)) {
        Ok(entries) => {
            for entry in entries {
                let name = match entry {
                    Ok(entry) => entry.file_name().to_string_lossy().into_owned(),
                    Err(error) => {
                        problems.push(format!("{id}: {}", ErrorChain(&error)));
                        continue;
                    }
                };
                if name != snapshot_name && name != EXAMPLE_FILE {
                    problems.push(format!(
                        "{id} is an exchange kind, so its folder holds only {snapshot_name} and {EXAMPLE_FILE}, not {name}"
                    ));
                }
            }
        }
        Err(error) => problems.push(format!("{id}: {}", ErrorChain(&error))),
    }
    match read_json(&snapshot_path(schemas, id, current)) {
        Ok(snapshot) if snapshot == *kind.schema() => {}
        Ok(_) => problems.push(format!(
            "the schema of {id} version {current} differs from {snapshot_name}. An exchange format change needs a new version: raise the version, delete {snapshot_name} and snapshot the new version"
        )),
        Err(reason) => problems.push(missing_snapshot(id, current, current, &reason)),
    }
    problems.extend(check_example(kind, schemas));
    problems
}

fn missing_snapshot(id: &str, version: u32, current: u32, reason: &str) -> String {
    if version == current {
        format!(
            "{id} has no readable snapshot of version {current} ({reason}). Run the kind history test with {WRITE_SNAPSHOTS_VARIABLE}=1 to write it, then review and commit it"
        )
    } else {
        format!("{id} has no readable snapshot of version {version} ({reason})")
    }
}

/// One migration step against its fixtures and the schemas on each side.
fn check_step(
    kind: &Kind,
    schemas: &Path,
    from: u32,
    before_schema: Option<&Value>,
    after_schema: Option<&Value>,
) -> Vec<String> {
    let id = kind.id();
    let step = format!("{id} step v{from} to v{}", from + 1);
    let (before_path, after_path) = step_paths(schemas, id, from);
    let (before, after) = match (read_json(&before_path), read_json(&after_path)) {
        (Ok(before), Ok(after)) => (before, after),
        (before, after) => {
            return [before.err(), after.err()]
                .into_iter()
                .flatten()
                .map(|reason| format!("{step} needs its fixture: {reason}"))
                .collect();
        }
    };
    let mut problems = Vec::new();
    match kind.stored_version(&before) {
        Ok(version) if version == from => {}
        Ok(version) => problems.push(format!("{step}: the before fixture is version {version}")),
        Err(error) => problems.push(format!("{step}: the before fixture {}", ErrorChain(&error))),
    }
    for (side, value, schema) in [
        ("before", &before, before_schema),
        ("after", &after, after_schema),
    ] {
        if let Some(schema) = schema
            && let Err(found) = crate::json_schema::validate(schema, value)
        {
            for problem in found {
                problems.push(format!(
                    "{step}: the {side} fixture does not match its version's schema: {problem}"
                ));
            }
        }
    }
    let context = match fixture_context() {
        Ok(context) => context,
        Err(problem) => return vec![problem],
    };
    match kind.step(before, from, &context) {
        Ok(stepped) if stepped == after => {}
        Ok(stepped) => problems.push(format!(
            "{step} does not produce the after fixture. It produces:\n{}",
            pretty(&stepped)
        )),
        Err(error) => problems.push(format!("{step} fails: {}", ErrorChain(&error))),
    }
    problems
}

/// The example is a current document, and upgrading it changes nothing.
fn check_example(kind: &Kind, schemas: &Path) -> Vec<String> {
    let id = kind.id();
    let path = kind_folder(schemas, id).join(EXAMPLE_FILE);
    let example = match read_json(&path) {
        Ok(example) => example,
        Err(reason) => return vec![format!("{id} needs {EXAMPLE_FILE}: {reason}")],
    };
    let mut problems = Vec::new();
    if let Err(error) = kind.require_current(&example) {
        problems.push(format!("{id} {EXAMPLE_FILE} {}", ErrorChain(&error)));
        return problems;
    }
    problems.extend(check_example_rules(kind, &example));
    let context = match fixture_context() {
        Ok(context) => context,
        Err(problem) => {
            problems.push(problem);
            return problems;
        }
    };
    match kind.upgrade(example.clone(), &context) {
        Ok(upgraded) if upgraded.value == example && upgraded.migrated_from.is_none() => {}
        Ok(_) => problems.push(format!("upgrading {id} {EXAMPLE_FILE} changed it")),
        Err(error) => problems.push(format!(
            "upgrading {id} {EXAMPLE_FILE} fails: {}",
            ErrorChain(&error)
        )),
    }
    problems
}

/// The example loads: it matches the schema and keeps the kind's own
/// rules, at a path where the kind keeps its files. The files it names are
/// not opened, since a kind's folder holds only its history.
fn check_example_rules(kind: &Kind, example: &Value) -> Vec<String> {
    let id = kind.id();
    let root = match tempfile::tempdir() {
        Ok(root) => root,
        Err(error) => {
            return vec![format!(
                "{id} {EXAMPLE_FILE}: no empty project folder to check it in: {}",
                ErrorChain(&error)
            )];
        }
    };
    let document = example_document(kind.location());
    let context = super::KindContext {
        root: root.path(),
        document: &document,
        named_files: super::NamedFiles::Skip,
    };
    match kind.load(example.clone(), &context) {
        Ok(_) => Vec::new(),
        Err(error) => (error.problems.iter())
            .map(|problem| format!("{id} {EXAMPLE_FILE} at {}: {problem}", document.display()))
            .collect(),
    }
}

/// A project-relative path where a kind at `location` keeps a file named
/// after the example, as a kind's rules may read the document's path.
pub(crate) fn example_document(location: super::Location) -> PathBuf {
    use super::Location;
    const STEM: &str = "example";
    match location {
        Location::Fixed(path) => PathBuf::from(path),
        Location::Patterns([pattern, ..]) => {
            PathBuf::from(pattern.trim_start_matches("**/").replacen('*', STEM, 1))
        }
        Location::Folder(folder) => Path::new(folder).join(format!("{STEM}.json")),
        Location::Scenes => Path::new("scenes").join(format!("{STEM}.json")),
        Location::Patterns([])
        | Location::Declared
        | Location::UserState(_)
        | Location::Exchange(_) => PathBuf::from(format!("{STEM}.json")),
    }
}

/// The context of a migration step run on a fixture.
fn fixture_context() -> Result<MigrationContext<'static>, String> {
    static LABELS: std::sync::OnceLock<LabelIndex> = std::sync::OnceLock::new();
    let labels = LABELS.get_or_init(|| {
        let mut labels = LabelIndex::default();
        for (scene, objects) in FIXTURE_SCENES {
            for object in *objects {
                labels.add(Path::new(scene), object);
            }
        }
        labels
    });
    let project = Uuid::parse(FIXTURE_PROJECT)
        .map_err(|error| format!("the fixture project UUID: {}", ErrorChain(&error)))?;
    Ok(MigrationContext::in_project(Path::new(FIXTURE_DOCUMENT), project).with_labels(labels))
}

/// Check the history of a kind with no Rust type: the snapshots from
/// `v1.json` up are schemas Steelgum checks, each step's fixtures match the
/// snapshots on either side, and the example matches the newest one. The
/// kind's owner tests that each step makes its after fixture.
pub fn check_files(schemas: &Path, id: &str) -> Vec<String> {
    let mut snapshots = Vec::new();
    let mut problems = Vec::new();
    while let Ok(snapshot) = read_json(&snapshot_path(schemas, id, snapshots.len() as u32 + 1)) {
        if let Err(problem) = crate::json_schema::check_schema(&snapshot) {
            problems.push(format!(
                "{id} v{}.json is not a schema Steelgum checks: {problem}",
                snapshots.len() + 1
            ));
        }
        snapshots.push(snapshot);
    }
    let Some(current) = snapshots.last() else {
        return vec![format!("{id} has no v1.json")];
    };
    let mut check = |what: String, value: Result<Value, String>, schema: &Value| match value {
        Ok(value) => {
            if let Err(found) = crate::json_schema::validate(schema, &value) {
                for problem in found {
                    problems.push(format!("{id} {what} does not match its schema: {problem}"));
                }
            }
        }
        Err(reason) => problems.push(format!("{id} needs {what}: {reason}")),
    };
    for (index, pair) in snapshots.windows(2).enumerate() {
        let from = index as u32 + 1;
        let (before, after) = step_paths(schemas, id, from);
        check(
            format!("the v{from} before fixture"),
            read_json(&before),
            &pair[0],
        );
        check(
            format!("the v{from} after fixture"),
            read_json(&after),
            &pair[1],
        );
    }
    let example = read_json(&kind_folder(schemas, id).join(EXAMPLE_FILE));
    check(EXAMPLE_FILE.to_owned(), example, current);
    problems
}

/// Write the current version's snapshot when it is missing. Returns
/// whether a file was written. An existing snapshot is never replaced.
/// `schemas` must be a canonical path.
pub fn write_missing_snapshot(kind: &Kind, schemas: &Path) -> io::Result<bool> {
    fs::create_dir_all(kind_folder(schemas, kind.id()))?;
    let text = format!("{}\n", pretty(kind.schema()));
    crate::file_edit::create_new(
        &snapshot_path(schemas, kind.id(), kind.version()),
        text.as_bytes(),
    )
}

/// Write the after fixture of the step from version `from` as the step
/// actually makes it from the before fixture, keeping the before
/// fixture's layout and key order. Returns the file written. Only the
/// explicit `cargo dev write-fixture` command calls it: a fixture written
/// from the code it tests proves nothing until a person reviews the diff.
/// `schemas` must be a canonical path.
pub fn write_after_fixture(kind: &Kind, schemas: &Path, from: u32) -> Result<PathBuf, String> {
    let id = kind.id();
    if from == 0 || from >= kind.version() {
        return Err(format!(
            "{id} has steps from version 1 to {}; there is no step from version {from}",
            kind.version() - 1
        ));
    }
    let (before_path, after_path) = step_paths(schemas, id, from);
    let before_text = fs::read_to_string(&before_path)
        .map_err(|error| format!("{}: {}", before_path.display(), ErrorChain(&error)))?;
    let before = crate::json_text::parse_value(before_text.as_bytes())
        .map_err(|error| format!("{}: {}", before_path.display(), ErrorChain(&error)))?;
    let stepped = kind
        .step(before, from, &fixture_context()?)
        .map_err(|error| {
            format!(
                "{id} step v{from} to v{} fails: {}",
                from + 1,
                ErrorChain(&error)
            )
        })?;
    let text = kind
        .write_text(&before_text, &stepped)
        .map_err(|error| ErrorChain(&error).to_string())?;
    let written = |error: io::Error| format!("{}: {}", after_path.display(), ErrorChain(&error));
    match fs::read(&after_path) {
        Ok(current) => {
            let folder = kind_folder(schemas, id);
            let name = after_path
                .strip_prefix(&folder)
                .map_err(|error| ErrorChain(&error).to_string())?;
            let replacement = crate::file_edit::Replacement {
                path: name,
                expected: &current,
                changed: text.as_bytes(),
            };
            crate::file_edit::replace_many(&folder, &[replacement])
                .map_err(|error| format!("{}: {}", after_path.display(), ErrorChain(&error)))?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !crate::file_edit::create_new(&after_path, text.as_bytes()).map_err(written)? {
                return Err(format!(
                    "{} appeared while it was written",
                    after_path.display()
                ));
            }
        }
        Err(error) => return Err(written(error)),
    }
    Ok(after_path)
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("{}: {}", path.display(), ErrorChain(&error)))?;
    crate::json_text::parse_value(text.as_bytes())
        .map_err(|error| format!("{}: {}", path.display(), ErrorChain(&error)))
}

fn pretty(value: &Value) -> String {
    match serde_json::to_string_pretty(value) {
        Ok(text) => text,
        Err(error) => format!("<not serialisable: {}>", ErrorChain(&error)),
    }
}

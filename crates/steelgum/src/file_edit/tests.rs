use std::fs;
use std::io;
use std::path::Path;

use super::{
    ReplaceError, Replacement, create_local_state, create_new, replace_each, replace_local_state,
    replace_many, replace_unchanged,
};

const FIRST: &str = "first.json";
const SECOND: &str = "second.json";

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join(FIRST), "{\"a\": 1}\n").unwrap();
    fs::write(folder.path().join(SECOND), "{\"b\": 1}\n").unwrap();
    folder
}

fn replacements() -> [Replacement<'static>; 2] {
    [
        Replacement {
            path: Path::new(FIRST),
            expected: b"{\"a\": 1}\n",
            changed: b"{\"a\": 2}\n",
        },
        Replacement {
            path: Path::new(SECOND),
            expected: b"{\"b\": 1}\n",
            changed: b"{\"b\": 2}\n",
        },
    ]
}

fn read(root: &Path, name: &str) -> String {
    fs::read_to_string(root.join(name)).unwrap()
}

#[test]
fn replaces_every_file() {
    let folder = project();
    let root = folder.path();
    replace_many(root, &replacements()).unwrap();
    assert_eq!(read(root, FIRST), "{\"a\": 2}\n");
    assert_eq!(read(root, SECOND), "{\"b\": 2}\n");
}

#[test]
fn a_stale_file_stops_every_write() {
    let folder = project();
    let root = folder.path();
    fs::write(root.join(SECOND), "{\"b\": 9}\n").unwrap();
    let error = replace_many(root, &replacements()).unwrap_err();
    assert!(
        matches!(&error, ReplaceError::Stale(path) if path == Path::new(SECOND)),
        "{error}"
    );
    assert_eq!(read(root, FIRST), "{\"a\": 1}\n");
    assert_eq!(read(root, SECOND), "{\"b\": 9}\n");
}

#[test]
fn a_missing_file_is_reported_by_path() {
    let folder = project();
    let root = folder.path();
    fs::remove_file(root.join(SECOND)).unwrap();
    let error = replace_many(root, &replacements()).unwrap_err();
    assert!(error.to_string().contains(SECOND), "{error}");
    assert_eq!(read(root, FIRST), "{\"a\": 1}\n");
}

#[test]
fn a_failed_second_write_puts_the_first_back() {
    let folder = project();
    let root = folder.path();
    let error = replace_each(root, &replacements(), |file, from, to| {
        if file.replacement.path == Path::new(SECOND) {
            return Err(io::Error::other("disk full"));
        }
        replace_unchanged(&file.requested, &file.target, from, to)
    })
    .unwrap_err();
    assert!(
        matches!(&error, ReplaceError::Write { path, .. } if path == Path::new(SECOND)),
        "{error}"
    );
    assert_eq!(read(root, FIRST), "{\"a\": 1}\n");
    assert_eq!(read(root, SECOND), "{\"b\": 1}\n");
}

#[test]
fn a_file_that_cannot_be_put_back_is_named() {
    let folder = project();
    let root = folder.path();
    let error = replace_each(root, &replacements(), |file, from, to| {
        let restoring = to == b"{\"a\": 1}\n";
        if file.replacement.path == Path::new(SECOND) || restoring {
            return Err(io::Error::other("disk full"));
        }
        replace_unchanged(&file.requested, &file.target, from, to)
    })
    .unwrap_err();
    let ReplaceError::Unrestored { unrestored, .. } = &error else {
        panic!("expected an unrestored error, got {error}");
    };
    assert_eq!(unrestored, &[Path::new(FIRST).to_owned()]);
    let message = error.to_string();
    assert!(
        message.contains(SECOND) && message.contains(FIRST),
        "{message}"
    );
    assert_eq!(read(root, FIRST), "{\"a\": 2}\n");
}

#[test]
fn replace_unchanged_refuses_a_changed_file() {
    let folder = project();
    let target = folder.path().canonicalize().unwrap().join(FIRST);
    let replaced = replace_unchanged(&target, &target, b"{\"a\": 0}\n", b"{}\n").unwrap();
    assert!(!replaced);
    assert_eq!(read(folder.path(), FIRST), "{\"a\": 1}\n");
}

#[test]
fn create_new_refuses_to_overwrite() {
    let folder = project();
    let root = folder.path().canonicalize().unwrap();
    assert!(!create_new(&root.join(FIRST), &b"{}\n"[..]).unwrap());
    assert_eq!(read(&root, FIRST), "{\"a\": 1}\n");
    assert!(create_new(&root.join("third.json"), &b"{}\n"[..]).unwrap());
    assert_eq!(read(&root, "third.json"), "{}\n");
}

#[test]
fn local_state_is_replaced_and_its_folder_created() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("state/nested/settings.json");
    replace_local_state(&path, b"{\"a\": 1}\n").unwrap();
    replace_local_state(&path, b"{\"a\": 2}\n").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"a\": 2}\n");
    let names: Vec<_> = fs::read_dir(path.parent().unwrap()).unwrap().collect();
    assert_eq!(names.len(), 1, "no staged file is left behind");
}

#[test]
fn local_state_creation_never_replaces() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("history/run.json");
    assert!(create_local_state(&path, &b"first"[..]).unwrap());
    assert!(!create_local_state(&path, &b"second"[..]).unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "first");
}

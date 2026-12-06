//! Moving files in an all-or-nothing batch with replacements.

use std::fs;
use std::path::Path;

use super::{Move, replace_and_move};
use crate::file_edit::{ReplaceError, Replacement};

const KEPT: &str = "kept.json";
const OLD: &str = "levels/room.json";
const NEW: &str = "scenes/room.json";
const KEPT_BEFORE: &[u8] = b"{\"a\": 1}\n";
const KEPT_AFTER: &[u8] = b"{\"a\": 2}\n";
const MOVED_BEFORE: &[u8] = b"{\"objects\": []}\n";
const MOVED_AFTER: &[u8] = b"{\"objects\": [], \"version\": 7}\n";

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    fs::write(root.join(KEPT), KEPT_BEFORE).unwrap();
    fs::create_dir(root.join("levels")).unwrap();
    fs::write(root.join(OLD), MOVED_BEFORE).unwrap();
    folder
}

fn replacements() -> [Replacement<'static>; 1] {
    [Replacement {
        path: Path::new(KEPT),
        expected: KEPT_BEFORE,
        changed: KEPT_AFTER,
    }]
}

fn moves() -> [Move<'static>; 1] {
    [Move {
        from: Path::new(OLD),
        to: Path::new(NEW),
        expected: MOVED_BEFORE,
        changed: MOVED_AFTER,
    }]
}

fn read(root: &Path, path: &str) -> Vec<u8> {
    fs::read(root.join(path)).unwrap()
}

/// Nothing in the batch was written: the replaced file and the moved
/// file's old path hold their original text, and no new file exists.
fn assert_untouched(root: &Path) {
    assert_eq!(read(root, KEPT), KEPT_BEFORE);
    assert_eq!(read(root, OLD), MOVED_BEFORE);
}

#[test]
fn replaces_and_moves_every_file() {
    let folder = project();
    let root = folder.path();
    replace_and_move(root, &replacements(), &moves()).unwrap();
    assert_eq!(read(root, KEPT), KEPT_AFTER);
    assert_eq!(read(root, NEW), MOVED_AFTER);
    assert!(!root.join(OLD).exists());
}

#[test]
fn an_existing_destination_is_refused_and_kept() {
    let folder = project();
    let root = folder.path();
    fs::create_dir(root.join("scenes")).unwrap();
    fs::write(root.join(NEW), b"other").unwrap();
    let error = replace_and_move(root, &replacements(), &moves()).unwrap_err();
    assert!(
        matches!(&error, ReplaceError::Exists(path) if path == Path::new(NEW)),
        "{error}"
    );
    assert_untouched(root);
    assert_eq!(read(root, NEW), b"other");
}

#[test]
fn a_stale_source_is_refused_before_anything_is_written() {
    let folder = project();
    let root = folder.path();
    fs::write(root.join(OLD), b"edited").unwrap();
    let error = replace_and_move(root, &replacements(), &moves()).unwrap_err();
    assert!(
        matches!(&error, ReplaceError::Stale(path) if path == Path::new(OLD)),
        "{error}"
    );
    assert_eq!(read(root, KEPT), KEPT_BEFORE);
    assert_eq!(read(root, OLD), b"edited");
    assert!(!root.join(NEW).exists());
}

#[test]
fn a_stale_replacement_removes_the_created_destinations() {
    let folder = project();
    let root = folder.path();
    fs::write(root.join(KEPT), b"edited").unwrap();
    let error = replace_and_move(root, &replacements(), &moves()).unwrap_err();
    assert!(
        matches!(&error, ReplaceError::Stale(path) if path == Path::new(KEPT)),
        "{error}"
    );
    assert_eq!(read(root, KEPT), b"edited");
    assert_eq!(read(root, OLD), MOVED_BEFORE);
    assert!(
        !root.join(NEW).exists(),
        "the created destination was undone"
    );
}

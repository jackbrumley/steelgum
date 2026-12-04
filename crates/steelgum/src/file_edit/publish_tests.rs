use std::fs;
use std::path::Path;

use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn creates_new_files_and_their_folders() -> TestResult {
    let project = tempfile::tempdir()?;
    let staging = tempfile::tempdir()?;
    fs::write(staging.path().join("a"), b"model")?;
    fs::write(staging.path().join("b"), b"image")?;
    let (a, b) = (staging.path().join("a"), staging.path().join("b"));
    publish_files(
        project.path(),
        &[
            Publication {
                path: Path::new("assets/models/crate.glb"),
                source: &a,
                replaces: None,
            },
            Publication {
                path: Path::new("crate.png"),
                source: &b,
                replaces: None,
            },
        ],
    )?;
    assert_eq!(
        fs::read(project.path().join("assets/models/crate.glb"))?,
        b"model"
    );
    assert_eq!(fs::read(project.path().join("crate.png"))?, b"image");
    Ok(())
}

#[test]
fn a_failure_removes_and_restores_what_was_written() -> TestResult {
    let project = tempfile::tempdir()?;
    let staging = tempfile::tempdir()?;
    fs::write(staging.path().join("new"), b"new")?;
    fs::write(project.path().join("old.glb"), b"old")?;
    fs::write(project.path().join("taken.png"), b"taken")?;
    let new = staging.path().join("new");
    let files = [
        Publication {
            path: Path::new("made.glb"),
            source: &new,
            replaces: None,
        },
        Publication {
            path: Path::new("old.glb"),
            source: &new,
            replaces: Some(b"old"),
        },
        Publication {
            path: Path::new("taken.png"),
            source: &new,
            replaces: None,
        },
    ];
    let error = publish_files(project.path(), &files).unwrap_err();
    assert!(matches!(error, PublishError::Exists(ref path) if path == Path::new("taken.png")));
    assert!(!project.path().join("made.glb").exists());
    assert_eq!(fs::read(project.path().join("old.glb"))?, b"old");
    assert_eq!(fs::read(project.path().join("taken.png"))?, b"taken");

    let stale = publish_files(
        project.path(),
        &[Publication {
            path: Path::new("old.glb"),
            source: &new,
            replaces: Some(b"something else"),
        }],
    )
    .unwrap_err();
    assert!(matches!(stale, PublishError::Stale(_)));
    let escape = publish_files(
        project.path(),
        &[Publication {
            path: Path::new("../outside.glb"),
            source: &new,
            replaces: None,
        }],
    )
    .unwrap_err();
    assert!(matches!(escape, PublishError::Project(_)));
    Ok(())
}

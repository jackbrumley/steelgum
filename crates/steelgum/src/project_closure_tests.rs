use std::path::{Path, PathBuf};

use super::*;

/// The repository root, whose `steelgum.json` is the door game.
fn door_game() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn copied(folder: &Path) -> tempfile::TempDir {
    let copy = tempfile::tempdir().expect("temporary folder");
    copy_closure(folder, copy.path()).expect("copy the closure");
    copy
}

fn paths(names: &[&str]) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
    paths.sort();
    paths
}

#[test]
fn the_door_game_closure_is_its_authored_data_and_the_files_it_names() {
    let copy = tempfile::tempdir().expect("temporary folder");
    let files = copy_closure(&door_game(), copy.path()).expect("copy the closure");
    assert_eq!(
        files,
        paths(&[
            "steelgum.json",
            "examples/door-game/scenes/room.json",
            "examples/door-game/scenes/camera-walls.json",
            "examples/door-game/models/lever.preview.json",
            "examples/door-game/sounds.json",
            "examples/door-game/sounds/door-open.wav",
            "examples/door-game/sounds/goal-reached.wav",
            "examples/door-game/sounds/plate-press.wav",
            "examples/door-game/camera.json",
            "examples/door-game/character.json",
            "playtests/door-character.json",
            "playtests/door-character-look.json",
            "playtests/door-character-rules.json",
            "playtests/door-lever.json",
            "playtests/door-room-analog.json",
            "playtests/door-room.json",
        ]),
        "game code, build output and unused files such as input.json stay behind"
    );
    for file in &files {
        assert!(
            copy.path().join(file).is_file(),
            "{} copied",
            file.display()
        );
    }
    // The copy is whole: its own closure is every file in it.
    let again = tempfile::tempdir().expect("temporary folder");
    assert_eq!(
        copy_closure(copy.path(), again.path()).expect("copy"),
        files
    );
}

#[test]
fn a_missing_file_a_document_names_is_an_error_naming_the_document() {
    let project = copied(&door_game());
    std::fs::remove_file(
        project
            .path()
            .join("examples/door-game/sounds/door-open.wav"),
    )
    .expect("remove the clip");
    let destination = tempfile::tempdir().expect("temporary folder");
    let error = copy_closure(project.path(), destination.path()).expect_err("a clip is missing");
    let ClosureError::Missing {
        path,
        referrer,
        pointer,
    } = &error
    else {
        panic!("{error:?}");
    };
    assert_eq!(path, Path::new("examples/door-game/sounds/door-open.wav"));
    assert_eq!(referrer, Path::new("examples/door-game/sounds.json"));
    assert_eq!(pointer, "/events/1/clips/0");
    assert!(
        error.to_string().contains("examples/door-game/sounds.json"),
        "{error}"
    );
    assert!(is_empty_folder(destination.path()), "nothing is copied");
}

#[test]
fn a_missing_bound_model_is_an_error_naming_the_manifest() {
    let project = copied(&door_game());
    std::fs::remove_file(
        project
            .path()
            .join("examples/door-game/models/lever.preview.json"),
    )
    .expect("remove the model");
    let destination = tempfile::tempdir().expect("temporary folder");
    let error = copy_closure(project.path(), destination.path()).expect_err("a model is missing");
    assert!(
        matches!(
            &error,
            ClosureError::Missing { referrer, pointer, .. }
                if referrer == Path::new("steelgum.json")
                    && pointer == "/rendering/scenes/0/preview_models/0/asset"
        ),
        "{error:?}"
    );
}

#[test]
fn a_destination_with_files_is_refused() {
    let destination = tempfile::tempdir().expect("temporary folder");
    std::fs::write(destination.path().join("notes.txt"), "keep").expect("write");
    let error = copy_closure(&door_game(), destination.path()).expect_err("not empty");
    assert!(matches!(error, ClosureError::NotEmpty(_)), "{error:?}");
}

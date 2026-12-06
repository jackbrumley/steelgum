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
            "scenes/room.json",
            "scenes/camera-walls.json",
            "scenes/curtain-room.json",
            "examples/door-game/models/lever.preview.json",
            "examples/door-game/sounds.json",
            "examples/door-game/sounds/door-open.wav",
            "examples/door-game/sounds/goal-reached.wav",
            "examples/door-game/sounds/plate-press.wav",
            "examples/door-game/camera.json",
            "examples/door-game/character.json",
            "playtests/curtain-room.json",
            "playtests/door-character.json",
            "playtests/door-character-look.json",
            "playtests/door-character-rules.json",
            "playtests/door-lever.json",
            "playtests/door-room-analog.json",
            "playtests/door-room-toggle.json",
            "playtests/door-room.json",
        ]),
        "game code, build output and unused files such as the capture shots stay behind"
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
    // The manifest names the model by the UUID it stored, which no file has now.
    assert!(
        matches!(
            &error,
            ClosureError::Unknown { referrer, pointer, .. }
                if referrer == Path::new("steelgum.json")
                    && pointer == "/rendering/scenes/0/preview_models/0/asset"
        ),
        "{error:?}"
    );
}

/// The door game with a texture image on the lever's preview model, named
/// by the UUID in the image's sidecar.
fn textured_lever() -> (tempfile::TempDir, crate::identity::Uuid) {
    let project = copied(&door_game());
    let root = project.path();
    let image = Path::new("examples/door-game/models/lever.png");
    std::fs::write(root.join(image), b"\x89PNG").expect("write the image");
    let uuid = crate::identity::files::identify(root, image)
        .expect("identify the image")
        .uuid;
    let lever = root.join("examples/door-game/models/lever.preview.json");
    let mut model: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&lever).expect("read")).expect("JSON");
    let part = &mut model["parts"][0];
    part["uvs"] = serde_json::json!([vec![
        [0.0, 0.0];
        part["positions"].as_array().unwrap().len()
    ]]);
    let (roughness, metallic) = (part["roughness"].clone(), part["metallic"].clone());
    part["material"] = serde_json::json!({
        "base_color": [1, 1, 1, 1],
        "metallic": metallic,
        "roughness": roughness,
        "base_color_texture": {
            "image": {"kind": "asset", "file": uuid},
            "sampler": {"wrap": ["repeat", "repeat"]}
        }
    });
    std::fs::write(&lever, model.to_string()).expect("write the model");
    (project, uuid)
}

#[test]
fn a_texture_named_by_uuid_is_copied_with_its_sidecar() {
    let (project, _) = textured_lever();
    let destination = tempfile::tempdir().expect("temporary folder");
    let files = copy_closure(project.path(), destination.path()).expect("copy");
    for file in [
        "examples/door-game/models/lever.png",
        "examples/door-game/models/lever.png.uid",
    ] {
        assert!(files.contains(&PathBuf::from(file)), "{file} in {files:?}");
        assert!(destination.path().join(file).is_file(), "{file} copied");
    }
}

#[test]
fn a_texture_uuid_no_file_has_is_an_error_naming_the_model() {
    let (project, uuid) = textured_lever();
    std::fs::remove_file(
        project
            .path()
            .join("examples/door-game/models/lever.png.uid"),
    )
    .expect("remove the sidecar");
    let destination = tempfile::tempdir().expect("temporary folder");
    let error = copy_closure(project.path(), destination.path()).expect_err("unknown UUID");
    assert!(
        matches!(
            &error,
            ClosureError::Unknown { uuid: found, referrer, pointer }
                if *found == uuid
                    && referrer == Path::new("examples/door-game/models/lever.preview.json")
                    && pointer == "/parts/0/material/base_color_texture/image/file"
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

/// The door game declaring the game kind `door.loot`, with the snapshot of
/// its version 1 and its example in the project's `schemas/` folder.
fn door_game_with_a_game_kind() -> tempfile::TempDir {
    let project = copied(&door_game());
    let root = project.path();
    let manifest_path = root.join(crate::project::MANIFEST_FILE);
    let mut manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&manifest_path).expect("read"))
            .expect("JSON");
    manifest["game"] = serde_json::json!({
        "id": "door",
        "kinds": [{"id": "door.loot", "version": 1}]
    });
    std::fs::write(&manifest_path, manifest.to_string()).expect("write the manifest");
    let schema = serde_json::json!({
        "title": "Loot table",
        "description": "What a crate drops.",
        "type": "object",
        "required": ["kind", "version", "drops"],
        "additionalProperties": false,
        "properties": {
            "kind": {"const": "door.loot", "description": "The document kind. Every Steelgum file names its kind."},
            "version": {"const": 1, "description": "The document version. Steelgum reads only this version; `steelgum --upgrade-project` raises older files."},
            "drops": {"type": "array", "items": {"type": "string"}}
        }
    });
    let schema_path = root.join("schemas/door.loot/v1.json");
    std::fs::create_dir_all(schema_path.parent().expect("folder")).expect("create the folder");
    std::fs::write(&schema_path, schema.to_string()).expect("write the schema");
    std::fs::write(
        root.join("schemas/door.loot/example.json"),
        r#"{"kind": "door.loot", "version": 1, "drops": ["ammo"]}"#,
    )
    .expect("write the example");
    project
}

#[test]
fn a_game_kinds_history_is_copied_so_the_copy_loads() {
    let project = door_game_with_a_game_kind();
    let destination = tempfile::tempdir().expect("temporary folder");
    let files = copy_closure(project.path(), destination.path()).expect("copy");
    for file in [
        "schemas/door.loot/v1.json",
        "schemas/door.loot/example.json",
    ] {
        assert!(files.contains(&PathBuf::from(file)), "{file} in {files:?}");
    }
    // The copy registers its game kind, so its own closure copies again.
    crate::documents::registered(destination.path()).expect("the copy's kinds register");
    let again = tempfile::tempdir().expect("temporary folder");
    assert_eq!(
        copy_closure(destination.path(), again.path()).expect("copy the copy"),
        files
    );
}

#[test]
fn a_game_kind_without_its_example_is_an_error_naming_the_declaration() {
    let project = door_game_with_a_game_kind();
    std::fs::remove_file(project.path().join("schemas/door.loot/example.json"))
        .expect("remove the example");
    let destination = tempfile::tempdir().expect("temporary folder");
    let error = copy_closure(project.path(), destination.path()).expect_err("no example");
    assert!(
        matches!(
            &error,
            ClosureError::Missing { path, referrer, pointer }
                if path == Path::new("schemas/door.loot/example.json")
                    && referrer == Path::new("steelgum.json")
                    && pointer == "/game/kinds/0"
        ),
        "{error:?}"
    );
}

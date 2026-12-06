use super::*;
use crate::identity::files::{self, sidecar_path};

const PARTS: &str = r#"[{"positions":[[0,0,0],[1,0,0],[0,1,0]],"normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],"indices":[0,1,2],"roughness":0.5}]"#;
const LEVER: &str = "01900000-0000-7000-8000-0000000000e1";

fn write(root: &Path, path: &str, text: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// A project with a preview model that stores its own UUID and a texture
/// whose UUID is in its sidecar.
fn project() -> (tempfile::TempDir, Uuid) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    let preview = format!(
        r#"{{"kind":"steelgum.preview-model","version":2,"uuid":"{LEVER}","parts":{PARTS}}}"#
    );
    write(root, "models/lever.preview.json", preview.as_bytes());
    write(root, "textures/paint.png", b"\x89PNG");
    let texture = files::identify(root, Path::new("textures/paint.png"))
        .unwrap()
        .uuid;
    (folder, texture)
}

#[test]
fn resolves_files_that_store_their_uuid_and_files_with_a_sidecar() {
    let (folder, texture) = project();
    let identified = ProjectFiles::load(folder.path()).unwrap();
    let lever = Uuid::parse(LEVER).unwrap();
    assert_eq!(
        identified.path(lever).unwrap(),
        Path::new("models/lever.preview.json")
    );
    assert_eq!(
        identified.path_buf(texture).unwrap(),
        Path::new("textures/paint.png")
    );
    assert_eq!(
        identified.uuid(Path::new("models/lever.preview.json")),
        Some(lever)
    );
    assert_eq!(
        identified.uuid(Path::new("textures/paint.png")),
        Some(texture)
    );
    assert!(identified.stores_own_uuid(Path::new("models/lever.preview.json")));
    assert!(!identified.stores_own_uuid(Path::new("textures/paint.png")));
    let previews: Vec<_> = identified.of_kind("steelgum.preview-model").collect();
    assert_eq!(previews, [(lever, Path::new("models/lever.preview.json"))]);
}

#[test]
fn a_sidecar_is_never_the_file_its_uuid_names() {
    // A sidecar stores a top-level `uuid` as a preview model does, but it
    // is the UUID of the file beside it.
    let (folder, texture) = project();
    let identified = ProjectFiles::load(folder.path()).unwrap();
    let sidecar = sidecar_path(Path::new("textures/paint.png"));
    assert_eq!(
        identified.path(texture).unwrap(),
        Path::new("textures/paint.png")
    );
    assert!(!identified.stores_own_uuid(&sidecar));
    assert_eq!(identified.uuid(&sidecar), None);
}

#[test]
fn an_unknown_uuid_names_the_fix() {
    let (folder, _) = project();
    let identified = ProjectFiles::load(folder.path()).unwrap();
    let unknown = Uuid::parse("01900000-0000-7000-8000-0000000000e9").unwrap();
    let error = identified.path(unknown).unwrap_err();
    assert!(matches!(error, ProjectFileError::Unknown(uuid) if uuid == unknown));
    let message = error.to_string();
    assert!(
        message.contains(&unknown.to_string()) && message.contains("--adopt-files"),
        "{message}"
    );
}

#[test]
fn two_preview_models_with_one_uuid_fail_to_load() {
    let (folder, _) = project();
    let copy = std::fs::read(folder.path().join("models/lever.preview.json")).unwrap();
    write(folder.path(), "models/previews/copy.json", &copy);
    let error = ProjectFiles::load(folder.path()).unwrap_err();
    assert!(matches!(error, ProjectFileError::Own { .. }), "{error:?}");
}

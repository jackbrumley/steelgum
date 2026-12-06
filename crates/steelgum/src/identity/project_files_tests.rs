use super::*;
use crate::identity::files::{self, sidecar_path};

fn write(root: &Path, path: &str, text: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// A project with a texture whose UUID is in its sidecar.
fn project() -> (tempfile::TempDir, Uuid) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    write(root, "textures/paint.png", b"\x89PNG");
    let texture = files::identify(root, Path::new("textures/paint.png"))
        .unwrap()
        .uuid;
    (folder, texture)
}

#[test]
fn resolves_files_with_a_sidecar() {
    let (folder, texture) = project();
    let identified = ProjectFiles::load(folder.path()).unwrap();
    assert_eq!(
        identified.path_buf(texture).unwrap(),
        Path::new("textures/paint.png")
    );
    assert_eq!(
        identified.uuid(Path::new("textures/paint.png")),
        Some(texture)
    );
    let sidecar = sidecar_path(Path::new("textures/paint.png"));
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

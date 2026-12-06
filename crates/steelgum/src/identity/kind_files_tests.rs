use super::*;

const PARTS: &str = r#"[{"positions":[[0,0,0],[1,0,0],[0,1,0]],"normals":[[0,0,1],[0,0,1],[0,0,1]],"colors":[[1,1,1,1],[1,1,1,1],[1,1,1,1]],"indices":[0,1,2],"roughness":0.5}]"#;
const DOOR: &str = "01900000-0000-7000-8000-0000000000d1";

fn preview(uuid: &str) -> String {
    format!(r#"{{"kind":"steelgum.preview-model","version":2,"uuid":"{uuid}","parts":{PARTS}}}"#)
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

#[test]
fn finds_a_preview_model_by_the_uuid_it_stores() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "assets/door.preview.json", &preview(DOOR));
    // Not matched by any pattern, so not a preview model.
    write(
        root.path(),
        "assets/door.json",
        &preview("01900000-0000-7000-8000-0000000000d2"),
    );
    let files = KindFiles::load(root.path()).unwrap();
    let uuid = Uuid::parse(DOOR).unwrap();
    assert_eq!(
        files.resolve(uuid, "steelgum.preview-model").unwrap(),
        Path::new("assets/door.preview.json")
    );
    assert_eq!(files.of_kind("steelgum.preview-model").count(), 1);
    let wrong = files.resolve(uuid, "steelgum.animation-clip").unwrap_err();
    assert!(matches!(wrong, KindFileError::WrongKind { .. }), "{wrong}");
    let missing = Uuid::parse("01900000-0000-7000-8000-0000000000d2").unwrap();
    let error = files
        .resolve(missing, "steelgum.preview-model")
        .unwrap_err();
    assert!(
        error.to_string().contains("no steelgum.preview-model file"),
        "{error}"
    );
}

#[test]
fn refuses_two_files_with_one_uuid() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "assets/door.preview.json", &preview(DOOR));
    write(root.path(), "assets/previews/copy.json", &preview(DOOR));
    let error = KindFiles::load(root.path()).unwrap_err();
    assert!(matches!(error, KindFileError::Duplicate { .. }), "{error}");
}

#[test]
fn leaves_out_an_older_file_without_its_uuid() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "assets/old.preview.json",
        &format!(r#"{{"parts":{PARTS}}}"#),
    );
    let files = KindFiles::load(root.path()).unwrap();
    assert_eq!(files.of_kind("steelgum.preview-model").count(), 0);
}

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::assets::{DEFAULT_FOLDER, provenance};

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn cc0() -> Provenance {
    provenance(
        "https://ambientcg.com/view?id=Concrete034",
        "ambientCG",
        "CC0-1.0",
        None,
        "2026-12-05",
    )
    .unwrap()
}

fn request(source: ImportSource, folder: &str) -> ImportRequest {
    ImportRequest {
        source,
        folder: PathBuf::from(folder),
        provenance: cc0(),
    }
}

/// A stand-in for the model loader: it reads a `.gltf` file's JSON, reports
/// its size and lists the URIs of its buffers and images, unescaping `%20`.
fn loads(path: &Path) -> Result<ModelCheck<u64>, String> {
    let bytes = fs::read(path)
        .map_err(|error| steelgum_platform::error_chain::ErrorChain(&error).to_string())?;
    let document: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|_| "not glTF JSON".to_owned())?;
    let files = ["buffers", "images"]
        .into_iter()
        .flat_map(|section| document[section].as_array().cloned().unwrap_or_default())
        .filter_map(|entry| Some(PathBuf::from(entry["uri"].as_str()?.replace("%20", " "))))
        .collect();
    Ok(ModelCheck {
        report: bytes.len() as u64,
        files,
    })
}

/// A `.gltf` model naming a buffer and a texture in a subfolder.
fn gltf_model(folder: &Path) -> PathBuf {
    fs::create_dir_all(folder.join("textures")).unwrap();
    fs::write(folder.join("crate.bin"), [0_u8; 12]).unwrap();
    fs::write(folder.join("textures/crate color.png"), png(64, 32)).unwrap();
    let model = folder.join("crate.gltf");
    fs::write(
        &model,
        r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"crate.bin","byteLength":12}],
            "images":[{"uri":"textures/crate%20color.png"}]}"#,
    )
    .unwrap();
    model
}

fn listed(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![root.join(DEFAULT_FOLDER)];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_none_or(|extension| extension != "uid") {
                files.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    files.sort();
    files
}

#[test]
fn imports_a_gltf_model_with_the_files_it_names() {
    let source = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let model = gltf_model(source.path());
    let report = import_asset(
        project.path(),
        &request(ImportSource::File(model), "props/crate"),
        loads,
    )
    .unwrap();
    assert_eq!(report.asset_type, AssetType::Model);
    let paths: Vec<_> = report.files.iter().map(|file| file.path.clone()).collect();
    assert_eq!(
        paths,
        [
            "assets/props/crate/crate.gltf",
            "assets/props/crate/crate.bin",
            "assets/props/crate/textures/crate color.png",
        ]
        .map(PathBuf::from)
    );
    assert_eq!(
        report.model,
        Some(fs::metadata(project.path().join(&paths[0])).unwrap().len())
    );
    assert_eq!(report.provenance, cc0());
    // Every copied file records its provenance in its sidecar.
    for file in &report.files {
        let stored = crate::identity::files::provenance(project.path(), &file.path).unwrap();
        assert_eq!(stored, Some(cc0()));
        assert_eq!(
            crate::identity::files::read(project.path(), &file.path).unwrap(),
            Some(file.uuid)
        );
    }
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["provenance"]["licence"], "CC0-1.0");
    assert_eq!(json["provenance"]["imported"], "2026-12-05");
}

#[test]
fn imports_a_texture_set_and_a_sound() {
    let source = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let mut maps = BTreeMap::new();
    for (role, name) in [
        (TextureRole::BaseColor, "Concrete_Color.png"),
        (TextureRole::Normal, "Concrete_NormalGL.png"),
        (TextureRole::Orm, "Concrete_ORM.png"),
    ] {
        let path = source.path().join(name);
        fs::write(&path, png(1024, 1024)).unwrap();
        assert_eq!(TextureRole::suggested_by(name), Some(role));
        maps.insert(role, path);
    }
    let set = import_asset(
        project.path(),
        &request(ImportSource::TextureSet(maps), "textures/concrete"),
        loads,
    )
    .unwrap();
    assert_eq!(set.asset_type, AssetType::Texture);
    assert_eq!(set.textures.len(), 3);
    assert_eq!(set.textures[1].role, Some(TextureRole::Normal));
    assert_eq!(set.textures[1].size, [1024, 1024]);
    assert!(set.model.is_none());

    let sound = source.path().join("door.wav");
    fs::write(&sound, crate::audio::wav::tone(22_050, 0.5, 440.)).unwrap();
    let audio = import_asset(
        project.path(),
        &request(ImportSource::File(sound), ""),
        loads,
    )
    .unwrap();
    let report = audio.audio.unwrap();
    assert_eq!((report.channels, report.sample_rate), (1, 22_050));
    assert!((report.seconds - 0.5).abs() < 0.001);
    assert_eq!(audio.files[0].path, PathBuf::from("assets/door.wav"));
    assert_eq!(listed(project.path()).len(), 4);
}

#[test]
fn refuses_broken_input_without_writing() {
    let source = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = source.path().join(name);
        fs::write(&path, bytes).unwrap();
        ImportSource::File(path)
    };
    let refusals = [
        (file("notes.txt", b"text"), "not a type Steelgum imports"),
        (file("fake.png", b"GIF89a"), "not a PNG"),
        (
            file("deep.png", &{
                let mut bytes = png(4, 4);
                bytes[24] = 16;
                bytes
            }),
            "16-bit",
        ),
        (file("noise.wav", b"RIFF....WAVEjunk"), "does not load"),
        (
            file(".hidden.wav", &crate::audio::wav::tone(8_000, 0.1, 440.)),
            "hidden",
        ),
        (
            file("escape.gltf", br#"{"images":[{"uri":"../outside.png"}]}"#),
            "own folder",
        ),
        (
            file("missing.gltf", br#"{"buffers":[{"uri":"gone.bin"}]}"#),
            "gone.bin",
        ),
        (file("bad.glb", b"glTF but not really"), "does not load"),
        (ImportSource::File(source.path().to_owned()), "not a file"),
        (
            ImportSource::TextureSet(BTreeMap::new()),
            "at least one map",
        ),
    ];
    for (source, expected) in refusals {
        let error = import_asset(project.path(), &request(source, ""), loads).unwrap_err();
        let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
        assert!(message.contains(expected), "{message}");
    }
    let model = file("model.gltf", b"{}");
    let error = import_asset(project.path(), &request(model, ""), |_: &Path| {
        Err::<ModelCheck<()>, _>("its skin has no joints".to_owned())
    })
    .unwrap_err();
    assert!(
        error.to_string().contains("its skin has no joints"),
        "{error}"
    );
    let outside = import_asset(
        project.path(),
        &request(
            file("a.wav", &crate::audio::wav::tone(8_000, 0.1, 440.)),
            "../out",
        ),
        loads,
    );
    assert!(outside.is_err());
    assert!(listed(project.path()).is_empty());
}

#[test]
fn never_replaces_an_asset_and_removes_a_copy_that_fails_its_check() {
    let source = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let model = gltf_model(source.path());
    let model_request = request(ImportSource::File(model), "crate");
    import_asset(project.path(), &model_request, loads).unwrap();
    let again = import_asset(project.path(), &model_request, loads).unwrap_err();
    assert!(matches!(again, AssetError::Exists(_)), "{again}");

    // The source loads, the copy does not: everything it wrote goes again.
    let other = tempfile::tempdir().unwrap();
    let second = gltf_model(other.path());
    let checks = std::cell::Cell::new(0);
    let failing_copy = |path: &Path| {
        checks.set(checks.get() + 1);
        if checks.get() == 1 {
            loads(path)
        } else {
            Err("the copy is truncated".to_owned())
        }
    };
    let error = import_asset(
        project.path(),
        &request(ImportSource::File(second), "second/model"),
        failing_copy,
    )
    .unwrap_err();
    assert!(error.to_string().contains("truncated"), "{error}");
    assert!(!project.path().join(DEFAULT_FOLDER).join("second").exists());
    assert_eq!(listed(project.path()).len(), 3);
}

#[test]
fn asset_types_follow_their_extensions() {
    assert_eq!(
        AssetType::of(Path::new("a/Model.GLB")),
        Some(AssetType::Model)
    );
    assert_eq!(AssetType::of(Path::new("a.wav")), Some(AssetType::Audio));
    assert_eq!(AssetType::of(Path::new("a.jpg")), None);
    for kind in AssetType::ALL {
        assert_eq!(AssetType::from_id(kind.id()), Some(kind));
        assert_eq!(serde_json::to_value(kind).unwrap(), kind.id());
    }
    assert_eq!(TextureRole::suggested_by("rock_normal_color.png"), None);
    assert_eq!(TextureRole::suggested_by("rock.png"), None);
}

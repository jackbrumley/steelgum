use std::fs;
use std::path::Path;

use super::*;

/// A project with a texture, a model, game data, Steelgum's own formats and
/// a hidden file.
fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (path, text) in [
        ("steelgum.json", "{}"),
        ("materials.json", "{}"),
        ("assets/brick.png", "png"),
        ("assets/models/crate.glb", "glb"),
        ("assets/data/loot.json", r#"{"items": []}"#),
        ("assets/walk.clip.json", "{}"),
        ("assets/body.preview.json", "{}"),
        ("assets/previews/pose.json", "{}"),
        (
            "assets/looks/scout.json",
            r#"{"kind": "steelgum.asset-look", "version": 1}"#,
        ),
        ("assets/.hidden.png", "png"),
        ("scenes/room.json", "{}"),
        ("target/debug/out.png", "png"),
    ] {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    folder
}

#[test]
fn identify_writes_a_sidecar_once_and_reads_it_back() {
    let folder = project();
    let root = folder.path();
    let file = Path::new("assets/brick.png");
    assert_eq!(read(root, file).unwrap(), None);
    let first = identify(root, file).unwrap();
    assert!(first.created);
    let text = fs::read_to_string(root.join("assets/brick.png.uid")).unwrap();
    assert_eq!(
        text,
        format!(
            "{{\n  \"kind\": \"steelgum.file-identity\",\n  \"version\": 1,\n  \"uuid\": \"{}\"\n}}\n",
            first.uuid
        )
    );
    let second = identify(root, file).unwrap();
    assert_eq!((second.uuid, second.created), (first.uuid, false));
    assert_eq!(read(root, file).unwrap(), Some(first.uuid));
}

#[test]
fn own_formats_missing_files_and_sidecars_get_no_sidecar() {
    let folder = project();
    let root = folder.path();
    for file in [
        "steelgum.json",
        "assets/walk.clip.json",
        "assets/body.preview.json",
        "assets/previews/pose.json",
        "assets/looks/scout.json",
        "scenes/room.json",
    ] {
        assert!(
            matches!(
                identify(root, Path::new(file)),
                Err(FileIdentityError::OwnFormat(_))
            ),
            "{file}"
        );
    }
    assert!(identify(root, Path::new("assets/missing.png")).is_err());
    identify(root, Path::new("assets/brick.png")).unwrap();
    assert!(matches!(
        identify(root, Path::new("assets/brick.png.uid")),
        Err(FileIdentityError::NotAFile(_))
    ));
    assert!(identify(root, Path::new("../outside.png")).is_err());
}

#[test]
fn the_index_maps_every_sidecar_to_its_file() {
    let folder = project();
    let root = folder.path();
    let brick = identify(root, Path::new("assets/brick.png")).unwrap().uuid;
    let model = identify(root, Path::new("assets/models/crate.glb"))
        .unwrap()
        .uuid;
    let index = FileIndex::load(root).unwrap();
    assert_eq!(index.path(brick).unwrap(), Path::new("assets/brick.png"));
    assert_eq!(
        index.uuid(Path::new("assets/models/crate.glb")),
        Some(model)
    );
    assert_eq!(index.iter().count(), 2);
    let unknown = Uuid::mint();
    assert!(matches!(
        index.path(unknown),
        Err(FileIdentityError::Unknown(uuid)) if uuid == unknown
    ));
}

#[test]
fn a_copied_sidecar_is_a_duplicate() {
    let folder = project();
    let root = folder.path();
    identify(root, Path::new("assets/brick.png")).unwrap();
    fs::copy(root.join("assets/brick.png"), root.join("assets/copy.png")).unwrap();
    fs::copy(
        root.join("assets/brick.png.uid"),
        root.join("assets/copy.png.uid"),
    )
    .unwrap();
    let error = FileIndex::load(root).unwrap_err();
    assert!(
        matches!(error, FileIdentityError::Duplicate { .. }),
        "{error:?}"
    );
}

/// The project upgrade and the kind history checks load with named files
/// skipped, which reads nothing from disk; validation reports orphans.
#[test]
fn an_orphan_sidecar_is_reported_only_when_named_files_are_checked() {
    let empty = tempfile::tempdir().unwrap();
    let kind = kinds::engine_kind::<FileIdentity>().unwrap();
    let sidecar = serde_json::to_value(FileIdentity::new(Uuid::mint(), None)).unwrap();
    let context = |named_files| KindContext {
        root: empty.path(),
        document: Path::new("assets/brick.png.uid"),
        named_files,
    };
    assert!(
        kind.load(sidecar.clone(), &context(NamedFiles::Skip))
            .is_ok()
    );
    let orphan = kind
        .load(sidecar, &context(NamedFiles::Check))
        .unwrap_err()
        .to_string();
    assert!(orphan.contains("orphan sidecar"), "{orphan}");
}

#[test]
fn orphan_and_malformed_sidecars_are_errors() {
    let folder = project();
    let root = folder.path();
    identify(root, Path::new("assets/brick.png")).unwrap();
    fs::rename(root.join("assets/brick.png"), root.join("assets/moved.png")).unwrap();
    let orphan = ErrorChain(&FileIndex::load(root).unwrap_err()).to_string();
    assert!(orphan.contains("orphan sidecar"), "{orphan}");

    fs::remove_file(root.join("assets/brick.png.uid")).unwrap();
    fs::write(
        root.join("assets/moved.png.uid"),
        r#"{"version": 1, "uuid": "not-a-uuid"}"#,
    )
    .unwrap();
    let malformed = ErrorChain(&FileIndex::load(root).unwrap_err()).to_string();
    assert!(malformed.contains("\"kind\""), "{malformed}");
}

#[test]
fn adopting_a_folder_mints_sidecars_for_files_without_one() {
    let folder = project();
    let root = folder.path();
    let brick = identify(root, Path::new("assets/brick.png")).unwrap().uuid;

    let dry = adopt_files(root, Path::new("assets"), true).unwrap();
    let files: Vec<&Path> = dry.adopted.iter().map(|file| file.file.as_path()).collect();
    assert_eq!(
        files,
        [
            Path::new("assets/data/loot.json"),
            Path::new("assets/models/crate.glb")
        ]
    );
    assert!(dry.adopted.iter().all(|file| !file.created));
    assert_eq!(dry.identified, 1);
    assert_eq!(dry.own_format.len(), 4, "{:?}", dry.own_format);
    assert!(!root.join("assets/models/crate.glb.uid").exists());

    let run = adopt_files(root, Path::new("assets"), false).unwrap();
    assert_eq!(run.adopted.len(), 2);
    assert!(run.adopted.iter().all(|file| file.created));
    let index = FileIndex::load(root).unwrap();
    assert_eq!(index.uuid(Path::new("assets/brick.png")), Some(brick));
    for adopted in &run.adopted {
        assert_eq!(index.uuid(&adopted.file), Some(adopted.uuid));
    }
    assert!(!root.join("target/debug/out.png.uid").exists());
    assert!(!root.join("assets/.hidden.png.uid").exists());

    let again = adopt_files(root, Path::new("assets"), false).unwrap();
    assert!(again.adopted.is_empty());
    assert_eq!(again.identified, 3);
}

#[test]
fn adopting_needs_a_folder_in_the_project() {
    let folder = project();
    let root = folder.path();
    assert!(matches!(
        adopt_files(root, Path::new("assets/brick.png"), true),
        Err(FileIdentityError::NotAFolder(_))
    ));
    assert!(adopt_files(root, Path::new("../elsewhere"), true).is_err());
    let whole = adopt_files(root, Path::new("."), true).unwrap();
    assert!(
        whole
            .adopted
            .iter()
            .all(|file| !file.file.starts_with("target"))
    );
}

#[test]
fn derived_file_uuids_depend_on_the_project_and_the_path() {
    let project = Uuid::parse(crate::kinds::history::FIXTURE_PROJECT).unwrap();
    let path = Path::new("assets/textures/color.png");
    assert_eq!(derive(project, path), derive(project, path));
    assert_eq!(
        derive(project, path),
        Uuid::derive(project, "file", None, "assets/textures/color.png")
    );
    assert_ne!(derive(project, path), derive(Uuid::mint(), path));
}

#[test]
fn sidecar_paths_add_and_remove_the_suffix() {
    assert_eq!(
        sidecar_path(Path::new("a/color.png")),
        Path::new("a/color.png.uid")
    );
    assert_eq!(
        sidecar_target(Path::new("a/color.png.uid")).unwrap(),
        Path::new("a/color.png")
    );
    assert_eq!(sidecar_target(Path::new("a/.uid")), None);
    assert_eq!(sidecar_target(Path::new("a/color.png")), None);
}

fn provenance_of(licence: &str) -> Provenance {
    Provenance {
        source: "https://example.com/brick-pack".into(),
        author: "A. Maker".into(),
        licence: Licence::parse(licence).unwrap(),
        purchase: Some("order 1234".into()),
        imported: IsoDate::parse("2026-12-05").unwrap(),
    }
}

#[test]
fn set_provenance_mints_or_keeps_the_identity_and_reads_back() {
    let folder = project();
    let root = folder.path();
    let model = Path::new("assets/models/crate.glb");
    let minted = set_provenance(root, model, provenance_of("CC0-1.0")).unwrap();
    assert_eq!(read(root, model).unwrap(), Some(minted));
    assert_eq!(
        provenance(root, model).unwrap(),
        Some(provenance_of("CC0-1.0"))
    );

    let brick = Path::new("assets/brick.png");
    let uuid = identify(root, brick).unwrap().uuid;
    assert_eq!(provenance(root, brick).unwrap(), None);
    let mut bought = provenance_of("LicenseRef-Store-Standard");
    assert_eq!(set_provenance(root, brick, bought.clone()).unwrap(), uuid);
    bought.purchase = None;
    assert_eq!(set_provenance(root, brick, bought.clone()).unwrap(), uuid);
    let text = fs::read_to_string(root.join("assets/brick.png.uid")).unwrap();
    assert_eq!(
        text,
        format!(
            "{{\n  \"kind\": \"steelgum.file-identity\",\n  \"version\": 1,\n  \"uuid\": \"{uuid}\",\n  \"provenance\": {{\n    \"source\": \"https://example.com/brick-pack\",\n    \"author\": \"A. Maker\",\n    \"licence\": \"LicenseRef-Store-Standard\",\n    \"imported\": \"2026-12-05\"\n  }}\n}}\n"
        )
    );
    assert_eq!(provenance(root, brick).unwrap(), Some(bought));
    assert_eq!(FileIndex::load(root).unwrap().iter().count(), 2);
}

#[test]
fn set_provenance_refuses_empty_text_and_own_formats() {
    let folder = project();
    let root = folder.path();
    let mut empty = provenance_of("MIT");
    empty.source = " ".into();
    assert!(matches!(
        set_provenance(root, Path::new("assets/brick.png"), empty),
        Err(FileIdentityError::Provenance(ProvenanceError::Empty(
            "source"
        )))
    ));
    assert!(!root.join("assets/brick.png.uid").exists());
    assert!(matches!(
        set_provenance(root, Path::new("scenes/room.json"), provenance_of("MIT")),
        Err(FileIdentityError::OwnFormat(_))
    ));
}

#[test]
fn sidecars_with_unknown_or_invalid_provenance_fields_do_not_load() {
    let folder = project();
    let root = folder.path();
    let uuid = identify(root, Path::new("assets/brick.png")).unwrap().uuid;
    let sidecar = root.join("assets/brick.png.uid");
    for (provenance, expected) in [
        (
            r#"{"source": "s", "author": "a", "licence": "MIT", "imported": "2026-12-05", "price": 3}"#,
            "price",
        ),
        (
            r#"{"source": "s", "author": "a", "licence": "Mine", "imported": "2026-12-05"}"#,
            "SPDX",
        ),
        (
            r#"{"source": "s", "author": "a", "licence": "MIT", "imported": "2026-02-30"}"#,
            "calendar date",
        ),
        (
            r#"{"source": " ", "author": "a", "licence": "MIT", "imported": "2026-12-05"}"#,
            "source is empty",
        ),
    ] {
        fs::write(
            &sidecar,
            format!(
                r#"{{"kind": "steelgum.file-identity", "version": 1, "uuid": "{uuid}", "provenance": {provenance}}}"#
            ),
        )
        .unwrap();
        let error = ErrorChain(&FileIndex::load(root).unwrap_err()).to_string();
        assert!(error.contains(expected), "{expected}: {error}");
    }
    let unknown = format!(
        r#"{{"kind": "steelgum.file-identity", "version": 1, "uuid": "{uuid}", "origin": "x"}}"#
    );
    fs::write(&sidecar, unknown).unwrap();
    let error = ErrorChain(&FileIndex::load(root).unwrap_err()).to_string();
    assert!(error.contains("origin"), "{error}");
}

use std::path::Path;

use glam::{Mat4, Vec3};
use serde_json::json;

use super::*;
use crate::kinds::{EngineKind, engine};

const MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Test",
  "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
  "runner": null,
  "assets": null
}
"#;

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    for (path, text) in [
        ("steelgum.json", MANIFEST),
        (
            "scenes/room.json",
            r#"{"version":1,"objects":[{"id":"player-start","center":[0,0.5,0],"size":[1,1,1],"color":[1,1,1],"solid":false}]}"#,
        ),
        ("models/body.glb", "glTF"),
        ("models/coat.glb", "glTF"),
        ("models/lamp.json", "{}"),
    ] {
        std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
        std::fs::write(root.join(path), text).unwrap();
    }
    folder
}

fn dressed() -> AssetLook {
    AssetLook {
        layers: vec![LookLayer {
            path: "models/coat.glb".into(),
            hide_joints: vec!["spine".into()],
        }],
        attachments: vec![LookAttachment {
            id: "lamp".into(),
            asset: "models/lamp.json".into(),
            joint: "hand_r".into(),
            offset: LookOffset {
                translation: [0., 0.1, 0.],
                rotation_degrees: [0., 90., 0.],
                scale: 1.,
            },
        }],
        ..AssetLook::of("Walker", "models/body.glb".into())
    }
}

fn pointers(root: &Path, value: serde_json::Value) -> Vec<String> {
    let kind = engine().unwrap().get(AssetLook::ID.as_str()).unwrap();
    let context = KindContext {
        root,
        document: Path::new("looks/walker.json"),
        named_files: crate::kinds::NamedFiles::Check,
    };
    match kind.load(value, &context) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .problems
            .into_iter()
            .map(|problem| problem.pointer)
            .collect(),
    }
}

#[test]
fn registers_with_a_checkable_schema() {
    let kind = engine()
        .unwrap()
        .get(AssetLook::ID.as_str())
        .expect("looks are registered");
    assert_eq!(kind.version(), LOOK_VERSION);
    assert_eq!(kind.location(), Location::Declared);
    let schema = kind.schema();
    crate::json_schema::check_schema(schema).unwrap();
    assert_eq!(schema["properties"]["version"]["const"], 1);
    assert_eq!(schema["additionalProperties"], false);
    let offset = &schema["$defs"]["LookOffset"];
    assert_eq!(offset["properties"]["scale"]["minimum"], 0.001);
}

#[test]
fn accepts_a_dressed_look_and_reports_each_problem_where_it_is() {
    let folder = project();
    let root = folder.path();
    let look = serde_json::to_value(dressed()).unwrap();
    assert_eq!(pointers(root, look.clone()), Vec::<String>::new());

    let mut broken = look.clone();
    broken["base"] = json!("models/missing.glb");
    broken["layers"] = json!([{"path": "models/missing.glb"}, {"path": "models/lamp.json"}]);
    broken["attachments"] = json!([
        {"id": "Lamp", "asset": "models/lamp.png", "joint": "hand_r"},
        {"id": "Lamp", "asset": "models/lamp.json", "joint": "hand_l"},
    ]);
    let found = pointers(root, broken);
    for pointer in [
        "/base",
        "/layers/0/path",
        "/layers/1/path",
        "/attachments/0/id",
        "/attachments/0/asset",
        "/attachments/1/id",
    ] {
        assert!(
            found.iter().any(|found| found == pointer),
            "{pointer} in {found:?}"
        );
    }
    // The schema already rejects an empty joint and a zero scale, before
    // the look's own rules run.
    let mut empty = look.clone();
    empty["attachments"][0]["joint"] = json!("");
    assert!(!pointers(root, empty).is_empty());
    let mut zero = look.clone();
    zero["attachments"][0]["offset"]["scale"] = json!(0);
    assert!(!pointers(root, zero).is_empty());
    let mut unknown = look;
    unknown["colour"] = json!("red");
    assert!(!pointers(root, unknown).is_empty());
}

/// Found by the kind loader property tests: the project upgrade and
/// rules-only runs load with `NamedFiles::Skip`, and a look still opened
/// its model files, so its own example failed in an empty folder.
#[test]
fn checks_only_its_own_data_when_named_files_are_skipped() {
    let empty = tempfile::tempdir().unwrap();
    let kind = engine().unwrap().get(AssetLook::ID.as_str()).unwrap();
    let context = |named_files| KindContext {
        root: empty.path(),
        document: Path::new("looks/walker.json"),
        named_files,
    };
    let look = serde_json::to_value(dressed()).unwrap();
    assert!(kind.load(look.clone(), &context(NamedFiles::Skip)).is_ok());
    assert!(
        kind.load(look.clone(), &context(NamedFiles::Check))
            .is_err()
    );

    let mut outside = look.clone();
    outside["base"] = json!("../body.glb");
    outside["layers"][0]["path"] = json!("models/coat.png");
    let error = kind.load(outside, &context(NamedFiles::Skip)).unwrap_err();
    let found: Vec<&str> = (error.problems.iter())
        .map(|problem| problem.pointer.as_str())
        .collect();
    assert_eq!(found, ["/base", "/layers/0/path"]);
}

#[test]
fn rejects_a_newer_version_than_this_engine_reads() {
    let folder = project();
    let mut look = serde_json::to_value(dressed()).unwrap();
    look["version"] = json!(LOOK_VERSION + 1);
    assert_eq!(pointers(folder.path(), look), ["/version"]);
}

#[test]
fn an_attachment_follows_its_joint_with_its_offset() {
    let offset = LookOffset {
        translation: [0., 0.1, 0.],
        rotation_degrees: [0., 90., 0.],
        scale: 2.,
    };
    let joint = Mat4::from_translation(Vec3::new(1., 2., 3.));
    let world = offset.world(joint);
    let origin = world.transform_point3(Vec3::ZERO);
    assert!(
        (origin - Vec3::new(1., 2.1, 3.)).length() < 1e-5,
        "{origin}"
    );
    // A quarter turn about Y takes the model's +X to −Z, doubled by the scale.
    let along = world.transform_vector3(Vec3::X);
    assert!((along - Vec3::new(0., 0., -2.)).length() < 1e-5, "{along}");
    assert_eq!(LookOffset::default().world(joint), joint);
}

#[test]
fn saving_declares_the_folder_then_replaces_the_look() {
    let folder = project();
    let root = folder.path();
    assert_eq!(super::folder(root).unwrap(), None);
    let receipt = save(root, "walker", &dressed()).unwrap();
    assert!(receipt.created);
    assert_eq!(receipt.path, Path::new("looks/walker.json"));
    assert_eq!(super::folder(root).unwrap(), Some(DEFAULT_FOLDER.into()));
    assert_eq!(
        load(root, Path::new("looks/walker.json")).unwrap(),
        dressed()
    );

    let plain = AssetLook::of("Walker", "models/body.glb".into());
    let receipt = save(root, "walker", &plain).unwrap();
    assert!(!receipt.created);
    assert_eq!(load(root, Path::new("looks/walker.json")).unwrap(), plain);
    // The folder is declared once.
    let manifest = std::fs::read_to_string(root.join("steelgum.json")).unwrap();
    assert_eq!(manifest.matches(DEFAULT_DECLARATION).count(), 1);
    assert!(save(root, "Walker Two", &plain).is_err());
}

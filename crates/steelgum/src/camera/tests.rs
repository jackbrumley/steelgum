use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::kinds::{self, KindContext};

/// A profile with one rig of each kind and an optic.
pub(super) fn profile_json() -> Value {
    json!({
        "kind": "steelgum.camera-profile",
        "version": 4,
        "default_rig": "eyes",
        "rigs": [
            {
                "id": "eyes",
                "view": {
                    "kind": "first_person",
                    "eye": {"kind": "subject"},
                    "offset": [0, 0, 0],
                    "hidden": {"regions": ["head"], "joints": ["head"], "joint_weight": 0.5}
                },
                "fov": {"default_degrees": 70, "aim_degrees": 50, "zoom_degrees": 20, "blend_seconds": 0.2},
                "near_clip": 0.02
            },
            {
                "id": "shoulder",
                "view": {
                    "kind": "shoulder",
                    "pivot": {"kind": "subject"},
                    "offset": [0.6, 0.2, 2.3],
                    "aim_offset": [0.6, 0.1, 1.5],
                    "aim_blend_seconds": 0.2,
                    "pitch_limits_degrees": [-60, 0],
                    "probe_radius": 0.2,
                    "ease_out_seconds": 0.2,
                    "converge_metres": [1, 300],
                    "converge_seconds": 0.0,
                    "hide_subject_metres": 0.0,
                    "fallback": {"kind": "pull_in"}
                },
                "fov": {"default_degrees": 60, "aim_degrees": 45, "zoom_degrees": 45, "blend_seconds": 0.2},
                "near_clip": 0.05
            },
            {
                "id": "overview",
                "view": {
                    "kind": "orbit",
                    "center": {"kind": "point", "position": [0, 0, 0]},
                    "distance": 10,
                    "yaw_degrees": 0,
                    "pitch_degrees": 30,
                    "follows_view": false,
                    "pitch_limits_degrees": [-80, 80],
                    "framing_offset": 0.0,
                    "distance_limits_metres": [10, 10],
                    "pull_in": {"kind": "none"}
                },
                "fov": {"default_degrees": 50, "aim_degrees": 50, "zoom_degrees": 50, "blend_seconds": 0},
                "near_clip": 0.1
            }
        ],
        "lenses": [{
            "id": "optic",
            "view": {"kind": "active_camera"},
            "fov_degrees": 70,
            "magnification": 4,
            "near_clip": 0.05,
            "target_size": [512, 512],
            "display": {"kind": "overlay", "screen_fraction": 0.7, "eyepiece": {"kind": "square"}},
            "shown": {"kind": "fov_mode", "mode": "zoom"}
        }]
    })
}

pub(super) fn profile() -> CameraProfile {
    check(profile_json()).expect("a valid profile")
}

fn check(value: Value) -> Result<CameraProfile, kinds::KindError> {
    kinds::load::<CameraProfile>(
        value,
        &KindContext {
            root: Path::new("."),
            document: Path::new("camera.json"),
            named_files: NamedFiles::Check,
        },
    )
}

fn pointers(value: Value) -> Vec<String> {
    check(value)
        .expect_err("an invalid profile")
        .problems
        .into_iter()
        .map(|problem| problem.pointer)
        .collect()
}

#[test]
fn a_profile_with_every_rig_kind_loads() {
    let profile = profile();
    assert_eq!(profile.rig_names(), ["eyes", "shoulder", "overview"]);
    assert_eq!(profile.regions(), ["head"]);
    assert_eq!(profile.rig_index("overview"), Ok(2));
}

#[test]
fn rule_breaks_are_reported_at_their_pointers() {
    let mut value = profile_json();
    value["default_rig"] = json!("missing");
    value["rigs"][1]["id"] = json!("eyes");
    value["rigs"][1]["view"]["pitch_limits_degrees"] = json!([10, -10]);
    value["rigs"][1]["view"]["converge_metres"] = json!([5, 1]);
    value["rigs"][2]["view"]["pitch_degrees"] = json!(85);
    value["rigs"][0]["view"]["hidden"]["regions"] = json!(["Head"]);
    value["lenses"][0]["target_size"] = json!([8, 512]);
    assert_eq!(
        pointers(value),
        [
            "/rigs/0/view/hidden/regions",
            "/rigs/1/id",
            "/rigs/1/view/pitch_limits_degrees",
            "/rigs/1/view/converge_metres",
            "/rigs/2/view/pitch_degrees",
            "/default_rig",
            "/lenses/0/target_size",
        ]
    );
}

#[test]
fn fallback_spot_breaks_are_reported_at_their_pointers() {
    let mut value = profile_json();
    let spot = |id: &str, offset: [f32; 3]| json!({"id": id, "offset": offset, "aim_offset": [-0.6, 0.1, 1.5], "bonus": 0});
    value["rigs"][1]["view"]["fallback"] = json!({
        "kind": "spots",
        "spots": [spot("left", [-0.6, 0.2, 2.3]), spot("left", [0.01, 0., 0.]), spot("Up", [0., 1., 0.])],
        "own_bonus": 0.1,
        "stay_bonus": 0.05,
        "inside_metres": 0.45,
        "framing_axis": [0, 0.5, 1],
        "framing_weight": 0.5,
        "move_seconds": 0.2
    });
    assert_eq!(
        pointers(value),
        [
            "/rigs/1/view/fallback/spots/1/id",
            "/rigs/1/view/fallback/spots/1/offset",
            "/rigs/1/view/fallback/spots/2/id",
        ]
    );
}

#[test]
fn a_version_1_profile_upgrades_to_its_old_behaviour() {
    let mut value = profile_json();
    value["version"] = json!(1);
    let added = [
        (
            1,
            [
                "pivot",
                "fallback",
                "converge_seconds",
                "hide_subject_metres",
            ]
            .as_slice(),
        ),
        (
            2,
            ["framing_offset", "distance_limits_metres", "pull_in"].as_slice(),
        ),
    ];
    for (rig, fields) in added {
        let view = value["rigs"][rig]["view"].as_object_mut().expect("a view");
        for field in fields {
            assert!(view.remove(*field).is_some(), "{field}");
        }
    }
    let kind = kinds::engine_kind::<CameraProfile>().expect("a registered kind");
    let upgraded = kind
        .upgrade(
            value,
            &kinds::MigrationContext::without_project(Path::new("camera.json")),
        )
        .expect("an upgrade");
    assert_eq!(upgraded.migrated_from, Some(1));
    assert_eq!(upgraded.value, profile_json());
}

#[test]
fn schema_breaks_name_the_field() {
    let mut value = profile_json();
    value["rigs"][0]["fov"]["default_degrees"] = json!(200);
    value["rigs"][2]["view"]["kind"] = json!("dolly");
    let found = pointers(value);
    assert!(
        found
            .iter()
            .any(|pointer| pointer.starts_with("/rigs/0/fov")),
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .any(|pointer| pointer.starts_with("/rigs/2/view")),
        "{found:?}"
    );
}

#[test]
fn a_profile_without_a_header_is_refused() {
    let mut value = profile_json();
    value.as_object_mut().expect("an object").remove("kind");
    assert!(check(value).is_err());
}

#[test]
fn the_magnified_lens_narrows_its_field_of_view() {
    let lens = &profile().lenses[0];
    let narrowed = lens.magnified_fov_degrees();
    let expected = (2. * ((35f32).to_radians().tan() / 4.).atan()).to_degrees();
    assert!((narrowed - expected).abs() < 1e-4, "{narrowed}");
    assert!(lens.shown_in(FovMode::Zoom));
    assert!(!lens.shown_in(FovMode::Aim));
    assert_eq!(lens.aspect_ratio(), 1.);
    assert!((lens.fov_degrees_at(4.) - narrowed).abs() < 1e-6);
    assert!(lens.fov_degrees_at(8.) < narrowed);
    assert_eq!(lens.fov_degrees_at(1.), lens.fov_degrees);
}

#[test]
fn a_round_eyepiece_reticle_must_be_a_png_inside_the_assets_folder() {
    let with_reticle = |path: &str| {
        let mut value = profile_json();
        value["lenses"][0]["display"]["eyepiece"] = json!({
            "kind": "round",
            "surround_color": [0, 0, 0],
            "reticle": {"kind": "image", "path": path}
        });
        value
    };
    assert!(check(with_reticle("textures/reticle.png")).is_ok());
    let with_reticle = |path: &str| pointers(with_reticle(path));
    for path in [
        "../reticle.png",
        "/textures/reticle.png",
        "textures/reticle.jpg",
    ] {
        assert_eq!(
            with_reticle(path),
            ["/lenses/0/display/eyepiece/reticle/path"],
            "{path}"
        );
    }
}

#[test]
fn a_reticle_image_is_a_file_in_the_assets_folder() {
    let mut value = profile_json();
    assert_eq!(check(value.clone()).expect("valid").named_files(), []);
    value["lenses"][0]["display"]["eyepiece"] = json!({
        "kind": "round",
        "surround_color": [0, 0, 0],
        "reticle": {"kind": "image", "path": "textures/reticle.png"}
    });
    assert_eq!(
        check(value).expect("valid").named_files(),
        [kinds::NamedFile::path(
            "/lenses/0/display/eyepiece/reticle/path".into(),
            "textures/reticle.png".into(),
            kinds::FileBase::Assets,
        )]
    );
}

const MANIFEST: &str = r#"{"version":1,"name":"Cameras","scene":"scenes/room.json",
  "data_documents":[{"id":"camera","label":"Camera","path":"camera.json","kind":"steelgum.camera-profile"}]}"#;

#[test]
fn the_project_profile_loads_and_names_its_rigs() {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    std::fs::write(
        root.join("steelgum.json"),
        crate::project::test_manifest::upgrade(MANIFEST),
    )
    .expect("the manifest");
    std::fs::write(root.join("camera.json"), profile_json().to_string()).expect("the profile");
    let (path, profile) = load_profile(root)
        .expect("a readable profile")
        .expect("a listed profile");
    assert_eq!(path, Path::new("camera.json"));
    assert_eq!(profile.default_rig, "eyes");
    assert_eq!(
        rig_names(root).expect("the rig names"),
        ["eyes", "shoulder", "overview"]
    );
}

#[test]
fn a_second_profile_is_refused() {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    let manifest = MANIFEST.replace(
        r#""kind":"steelgum.camera-profile"}]"#,
        r#""kind":"steelgum.camera-profile"},
          {"id":"more","label":"More","path":"more.json","kind":"steelgum.camera-profile"}]"#,
    );
    std::fs::write(
        root.join("steelgum.json"),
        crate::project::test_manifest::upgrade(&manifest),
    )
    .expect("the manifest");
    for file in ["camera.json", "more.json"] {
        std::fs::write(root.join(file), profile_json().to_string()).expect("a profile");
    }
    let problem = load_profile(root).expect_err("two profiles").to_string();
    assert!(
        problem.contains("more than one camera profile"),
        "{problem}"
    );
}

#[test]
fn a_project_whose_documents_cannot_be_listed_is_not_blamed_on_the_profile() {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    // The game kind's schema is missing, so the project's kinds cannot register.
    let manifest = MANIFEST.replace(
        r#""version":1,"#,
        r#""version":1,"game":{"id":"test","kinds":[{"id":"test.loot","version":1}]},"#,
    );
    std::fs::write(
        root.join("steelgum.json"),
        crate::project::test_manifest::upgrade(&manifest),
    )
    .expect("the manifest");
    std::fs::write(root.join("camera.json"), profile_json().to_string()).expect("the profile");
    let error = load_profile(root).expect_err("the kinds do not register");
    assert!(matches!(error, ProfileLoadError::Documents(_)), "{error:?}");
    let shown = ErrorChain(&error).to_string();
    assert!(
        shown.starts_with("could not list the project's documents to find its camera profile: ")
            && shown.contains("could not read its schema schemas/test.loot/v1.json")
            && !shown.contains("camera profile is invalid"),
        "{shown}"
    );
}

#[test]
fn an_invalid_profile_is_named_as_the_camera_profile() {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    std::fs::write(
        root.join("steelgum.json"),
        crate::project::test_manifest::upgrade(MANIFEST),
    )
    .expect("the manifest");
    std::fs::write(root.join("camera.json"), "{").expect("the profile");
    let error = load_profile(root).expect_err("an unreadable profile");
    let shown = error.to_string();
    assert!(
        shown.starts_with("the camera profile is invalid: camera.json: "),
        "{shown}"
    );
}

#[test]
fn a_project_without_a_profile_has_no_rigs() {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    std::fs::write(
        root.join("steelgum.json"),
        crate::project::test_manifest::upgrade(
            r#"{"version":1,"name":"Bare","scene":"scenes/room.json"}"#,
        ),
    )
    .expect("the manifest");
    assert_eq!(load_profile(root).expect("no profile"), None);
    assert!(rig_names(root).expect("no rigs").is_empty());
}

#[test]
fn a_shoulder_pivots_on_an_eye_point_but_never_a_mount() {
    let mut value = profile_json();
    value["rigs"][1]["view"]["pivot"] =
        json!({"kind": "subject_point", "point": "eye", "when_missing": "subject_eye"});
    assert!(check(value.clone()).is_ok());
    value["rigs"][1]["view"]["pivot"] =
        json!({"kind": "subject_point", "point": "Eye", "when_missing": "error"});
    assert_eq!(pointers(value.clone()), ["/rigs/1/view/pivot/point"]);
    value["rigs"][1]["view"]["pivot"] = json!({"kind": "mount", "object": "rover",
        "offset": [0, 0, 0], "look": "subject"});
    assert_eq!(pointers(value), ["/rigs/1/view/pivot"]);
}

use std::path::Path;

use serde_json::{Value, json};

use crate::kinds::{LabelIndex, MigrationContext, engine_kind};
use crate::project::{MANIFEST_FILE, ProjectManifest};
use crate::scene_fixture::{object, project, scene};

/// The labels of the fixture project's scenes: `wall` in both.
fn labels() -> LabelIndex {
    let mut labels = LabelIndex::default();
    let room = [
        "door", "start", "west", "east", "north", "south", "floor", "ceiling", "origin", "wall",
    ];
    for label in room {
        labels.add(Path::new("levels/room.json"), label);
    }
    for label in ["arrival", "wall"] {
        labels.add(Path::new("scenes/yard.json"), label);
    }
    labels
}

fn upgrade(manifest: Value, labels: &LabelIndex) -> Result<Value, String> {
    let context =
        MigrationContext::in_project(Path::new(MANIFEST_FILE), project()).with_labels(labels);
    engine_kind::<ProjectManifest>()
        .expect("the manifest is registered")
        .upgrade(manifest, &context)
        .map(|upgraded| upgraded.value)
        .map_err(|error| steelgum_platform::error_chain::ErrorChain(&error).to_string())
}

/// A version 1 manifest whose starting scene is still outside `scenes/`,
/// as an older project keeps it, with every kind of reference.
fn older() -> Value {
    json!({
        "version": 1,
        "uuid": crate::kinds::history::FIXTURE_PROJECT,
        "name": "References",
        "scene": "levels/room.json",
        "runner": null,
        "assets": null,
        "gameplay_bindings": [
            {"scene": "levels/room.json", "role": "door", "object": "door"},
            {"scene": "scenes/yard.json", "role": "arrival", "object": "arrival"}
        ],
        "rendering": {
            "environment": {"background": [0, 0, 0], "ambient_brightness": 1, "sun_illuminance": 1,
                "sun_from": [0, 1, 0], "sun_shadows": false},
            "editor_only_objects": ["start", "wall"],
            "scenes": [{
                "scene": "levels/room.json",
                "enclosure_grid": {"spacing": 1, "west": "west", "east": "east", "north": "north",
                    "south": "south", "floor": "floor", "ceiling": "ceiling", "origin": "origin"},
                "editor_camera_start": {"anchor": "start", "offset": [0, 1, 0], "yaw_degrees": 0, "pitch_degrees": 0},
                "preview_models": [{"asset": "assets/door.preview.json", "objects": ["door"]}]
            }]
        }
    })
}

#[test]
fn every_scene_object_and_file_reference_becomes_a_uuid() {
    let upgraded = upgrade(older(), &labels()).expect("the manifest upgrades");
    let room = |label: &str| json!(object("levels/room.json", label));
    let room_scene = json!(scene("levels/room.json"));
    assert_eq!(upgraded["scene"], room_scene);
    let bindings = &upgraded["gameplay_bindings"];
    assert_eq!(bindings[0]["scene"], room_scene);
    assert_eq!(bindings[0]["object"], room("door"));
    assert_eq!(bindings[1]["scene"], json!(scene("scenes/yard.json")));
    assert_eq!(
        bindings[1]["object"],
        json!(object("scenes/yard.json", "arrival"))
    );
    let rendering = &upgraded["rendering"];
    // `wall` is defined in both scenes, so it names both objects.
    assert_eq!(
        rendering["editor_only_objects"],
        json!([
            room("start"),
            room("wall"),
            object("scenes/yard.json", "wall")
        ])
    );
    let settings = &rendering["scenes"][0];
    assert_eq!(settings["scene"], room_scene);
    for wall in [
        "west", "east", "north", "south", "floor", "ceiling", "origin",
    ] {
        assert_eq!(settings["enclosure_grid"][wall], room(wall), "{wall}");
    }
    assert_eq!(settings["editor_camera_start"]["anchor"], room("start"));
    let model = &settings["preview_models"][0];
    assert_eq!(model["objects"], json!([room("door")]));
    // The preview model file's own step derives the same UUID from its path.
    let file = crate::identity::files::derive(project(), Path::new("assets/door.preview.json"));
    assert_eq!(model["asset"], json!(file));
    let text = upgraded.to_string();
    ProjectManifest::parse(Path::new(MANIFEST_FILE), text.as_bytes()).expect("a current manifest");
}

#[test]
fn an_editor_only_label_no_scene_defines_is_refused() {
    let mut manifest = older();
    manifest["rendering"]["editor_only_objects"] = json!(["start", "ghost"]);
    let error = upgrade(manifest, &labels()).expect_err("an undefined label");
    assert!(
        error.contains("/rendering/editor_only_objects/1") && error.contains("no scene defines"),
        "{error}"
    );
}

#[test]
fn an_object_label_its_scene_does_not_define_is_refused() {
    let mut manifest = older();
    // `arrival` is the yard's, not the room's.
    manifest["gameplay_bindings"][0]["object"] = json!("arrival");
    let error = upgrade(manifest, &labels()).expect_err("a label of another scene");
    assert!(
        error.contains("/gameplay_bindings/0/object")
            && error.contains("levels/room.json does not define"),
        "{error}"
    );
    let mut manifest = older();
    manifest["rendering"]["scenes"][0]["preview_models"][0]["objects"] = json!(["arrival"]);
    let error = upgrade(manifest, &labels()).expect_err("a preview object of another scene");
    assert!(
        error.contains("/rendering/scenes/0/preview_models/0/objects/0"),
        "{error}"
    );
}

#[test]
fn object_references_need_the_scene_labels() {
    let context = MigrationContext::in_project(Path::new(MANIFEST_FILE), project());
    let error = engine_kind::<ProjectManifest>()
        .expect("the manifest is registered")
        .upgrade(older(), &context)
        .expect_err("no labels");
    let message = steelgum_platform::error_chain::ErrorChain(&error).to_string();
    assert!(message.contains("--upgrade-project"), "{message}");
}

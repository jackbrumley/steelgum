//! The collision layers objects block, set through scene operations.

use super::*;
use crate::{CollisionLayer, CollisionLayers};

fn blocks(folder: &tempfile::TempDir, id: &str) -> CollisionLayers {
    let text = std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap();
    Scene::from_json(&text).unwrap().object(id).unwrap().blocks
}

#[test]
fn set_object_replaces_the_layers_and_create_object_blocks_every_layer_by_default() {
    let folder = project();
    apply(
        &folder,
        json!([
            {"op": "set_object", "id": "north-wall", "blocks": ["projectiles", "camera"]},
            {"op": "create_object", "id": "crate", "center": [2, 0.5, 2], "size": [1, 1, 1]},
            {"op": "create_object", "id": "marker", "center": [-2, 0.5, 2], "size": [1, 1, 1],
             "blocks": []}
        ]),
    )
    .unwrap();
    assert_eq!(
        blocks(&folder, "north-wall"),
        CollisionLayers::of(&[CollisionLayer::Camera, CollisionLayer::Projectiles])
    );
    assert_eq!(blocks(&folder, "crate"), CollisionLayers::ALL);
    assert!(blocks(&folder, "marker").is_empty());
    let text = std::fs::read_to_string(folder.path().join("scenes/room.json")).unwrap();
    assert!(
        text.contains(r#""blocks": ["camera", "projectiles"]"#)
            || text.contains(r#""blocks":["camera","projectiles"]"#),
        "layers are written in enum order: {text}"
    );
}

#[test]
fn unknown_and_repeated_layers_are_refused() {
    for blocks in [json!(["walls"]), json!(["camera", "camera"]), json!([""])] {
        let batch = json!([{"op": "set_object", "id": "north-wall", "blocks": blocks}]);
        let parsed: Result<Vec<SceneOp>, _> = serde_json::from_value(batch);
        assert!(parsed.is_err(), "{blocks} is refused");
    }
}

use serde_json::{Value, json};

use super::*;

const ROOM: &str = include_str!("../../../../scenes/room.json");
const WALLS: &str = include_str!("../../../../scenes/camera-walls.json");

fn scene(text: &str) -> Scene {
    Scene::from_json(text).expect("a valid scene")
}

fn uuid(scene: &Scene, label: &str) -> Value {
    json!(scene.uuid_of(label).expect("the label"))
}

/// A route that starts in `room`, expects its plate, door and goal, and
/// also names `walls` and its objects: a transition from `walls` into
/// `room`, and an expectation in `walls`.
fn route(room: &Scene, walls: &Scene) -> Value {
    json!({
        "kind": "steelgum.playtest-route",
        "version": 2,
        "scene": room.uuid(),
        "expected_trigger": uuid(room, "plate"),
        "expected_door": uuid(room, "door"),
        "expected_transitions": [{
            "from": walls.uuid(),
            "to": room.uuid(),
            "exit": uuid(walls, "goal"),
            "arrival": uuid(room, "player")
        }],
        "steps": [{"hold": ["forward"], "ticks": 30, "expect": [{"scene": room.uuid(), "object": uuid(room, "goal")}]}],
        "expect": [
            {"scene": walls.uuid(), "object": uuid(walls, "marker")},
            {"object": uuid(room, "lever")}
        ],
        "max_ticks": 600
    })
}

#[test]
fn a_route_follows_a_duplicated_scene_by_label() {
    let (room, walls) = (scene(ROOM), scene(WALLS));
    let copy = room.copied();
    let mut value = route(&room, &walls);
    let changes = retarget(Path::new("route.json"), &mut value, &room, &copy).expect("retarget");
    let expected = route(&copy, &walls);
    // The transition still starts in the walls scene, through its own exit.
    assert_eq!(value, expected);
    assert_eq!(
        value["expected_transitions"][0]["from"],
        json!(walls.uuid())
    );
    assert_eq!(
        value["expected_transitions"][0]["exit"],
        uuid(&walls, "goal")
    );
    assert_eq!(value["expect"][0], route(&room, &walls)["expect"][0]);
    assert_eq!(value["max_ticks"], 600, "game-owned fields are kept");
    let pointers: Vec<&str> = changes
        .iter()
        .map(|change| change.pointer.as_str())
        .collect();
    assert_eq!(
        pointers,
        [
            "/scene",
            "/expected_trigger",
            "/expected_door",
            "/steps/0/expect/0/scene",
            "/steps/0/expect/0/object",
            "/expect/1/object",
            "/expected_transitions/0/to",
            "/expected_transitions/0/arrival",
        ]
    );
    assert_eq!(
        changes[1],
        RetargetedReference {
            pointer: "/expected_trigger".into(),
            before: room.uuid_of("plate").expect("plate"),
            after: copy.uuid_of("plate").expect("plate"),
        }
    );
}

#[test]
fn an_object_the_target_scene_lacks_is_an_error_naming_it() {
    let (room, walls) = (scene(ROOM), scene(WALLS));
    let original = route(&room, &walls);
    let mut value = original.clone();
    let error = retarget(Path::new("route.json"), &mut value, &room, &walls).expect_err("no plate");
    assert!(
        matches!(
            &error,
            PlaytestError::Unmatched { pointer, label, scene, .. }
                if pointer == "/expected_trigger" && label == "plate" && *scene == walls.uuid()
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("route.json"), "{error}");
    assert_eq!(value, original, "nothing is rewritten");
}

#[test]
fn a_route_that_names_other_scenes_only_is_unchanged() {
    let (room, walls) = (scene(ROOM), scene(WALLS));
    let copy = walls.copied();
    let mut value = json!({
        "kind": "steelgum.playtest-route",
        "version": 2,
        "scene": room.uuid(),
        "expect": [{"scene": room.uuid(), "object": uuid(&room, "goal")}]
    });
    let original = value.clone();
    let changes = retarget(Path::new("route.json"), &mut value, &walls, &copy).expect("retarget");
    assert!(changes.is_empty(), "{changes:?}");
    assert_eq!(value, original);
}

#[test]
fn an_older_route_is_refused() {
    let (room, walls) = (scene(ROOM), scene(WALLS));
    let mut value = json!({"scene": "scenes/room.json"});
    let error = retarget(Path::new("route.json"), &mut value, &room, &walls)
        .expect_err("a version 1 route");
    assert!(matches!(error, PlaytestError::Format { .. }), "{error:?}");
}

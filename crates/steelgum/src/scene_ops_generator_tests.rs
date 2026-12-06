//! Generators for the scene operation property tests: version 7 scenes
//! with objects, nested groups and triggers, and batches of operations as
//! an agent sends them, in JSON.
//!
//! A scene is written in version 6 with labels and raised through the
//! registered migration, as every test scene is, so its UUIDs derive from
//! the fixture project.

use proptest::prelude::*;
use serde_json::{Value, json};

/// Where the generated scene lives in its project.
pub const SCENE_FILE: &str = "scenes/room.json";

/// A project whose manifest lists one object, `o0`, as editor-only, so deleting
/// it leaves a reference elsewhere, and declares one typed property.
pub const MANIFEST: &str = r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,
  "rendering":{"environment":{"background":[0,0,0],"ambient_brightness":100,"sun_illuminance":1000,"sun_from":[0,1,0],"sun_shadows":false},"editor_only_objects":["061b9e91-908a-5f05-bbea-b9f8ebd87377"]},
  "object_properties":[{"id":"role","label":"Role","kind":"choice","choices":["shack","target"]}]}"#;

/// The parts of a generated scene, before it is written.
#[derive(Clone, Debug)]
pub struct SceneSpec {
    /// Each plain object's height above the ground, size and solidity.
    objects: Vec<(f32, [f32; 3], bool)>,
    /// A door with the trigger that opens it.
    door: bool,
    /// A mover with the trigger that activates it.
    gate: bool,
    /// How many objects each group takes, in order; each group after the
    /// first may also hold the one before it.
    groups: Vec<(usize, bool)>,
}

pub fn scene_spec() -> impl Strategy<Value = SceneSpec> {
    let object = (
        0.0f32..4.0,
        [0.1f32..2.0, 0.1f32..2.0, 0.1f32..2.0],
        any::<bool>(),
    );
    (
        prop::collection::vec(object, 1..7),
        any::<bool>(),
        any::<bool>(),
        prop::collection::vec((1usize..3, any::<bool>()), 0..3),
    )
        .prop_map(|(objects, door, gate, groups)| SceneSpec {
            objects,
            door,
            gate,
            groups,
        })
}

impl SceneSpec {
    /// The scene at version 7, as its text.
    pub fn text(&self) -> String {
        let mut objects: Vec<Value> = Vec::new();
        // Objects stand 3 m apart along X, so no two overlap.
        let mut place = |id: &str, height: f32, size: [f32; 3], extra: Value| {
            let mut object = json!({
                "id": id,
                "center": [objects.len() as f32 * 3.0, height, 0.0],
                "size": size,
                "color": [120, 130, 140],
            });
            for (key, value) in extra.as_object().into_iter().flatten() {
                object[key] = value.clone();
            }
            objects.push(object);
        };
        for (index, (height, size, solid)) in self.objects.iter().enumerate() {
            place(
                &format!("o{index}"),
                *height,
                *size,
                json!({"solid": solid}),
            );
        }
        if self.door {
            place("door", 1.0, [1.5, 2.0, 0.2], json!({"solid": true}));
            place(
                "plate",
                0.05,
                [1.0, 0.1, 1.0],
                json!({"solid": false,
                "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2}}),
            );
        }
        if self.gate {
            place(
                "gate",
                1.0,
                [2.0, 2.0, 0.2],
                json!({"solid": true,
                "mover": {"kind": "door", "axis": "y", "distance": 2, "speed": 4, "easing": "linear"}}),
            );
            place(
                "pad",
                0.05,
                [1.0, 0.1, 1.0],
                json!({"solid": false,
                "behavior": {"kind": "activate", "target": "gate", "on": "enter"}}),
            );
        }
        let mut groups: Vec<Value> = Vec::new();
        let mut next = 0;
        for (index, (count, nest)) in self.groups.iter().enumerate() {
            let end = (next + count).min(self.objects.len());
            let mut members: Vec<String> = (next..end).map(|at| format!("o{at}")).collect();
            next = end;
            if *nest && index > 0 {
                members.push(format!("g{}", index - 1));
            }
            if members.is_empty() {
                break;
            }
            groups.push(json!({"id": format!("g{index}"), "name": format!("Group {index}"), "members": members}));
        }
        let older = json!({"version": 6, "groups": groups, "objects": objects});
        let text = serde_json::to_string_pretty(&older).expect("the scene serializes");
        crate::scene_fixture::upgrade(&text, SCENE_FILE)
    }
}

impl SceneSpec {
    /// The labels of the scene's objects and of its groups.
    fn labels(&self) -> Labels {
        let mut objects: Vec<String> = (0..self.objects.len()).map(|at| format!("o{at}")).collect();
        if self.door {
            objects.extend(["door".to_owned(), "plate".to_owned()]);
        }
        if self.gate {
            objects.extend(["gate".to_owned(), "pad".to_owned()]);
        }
        let mut groups = Vec::new();
        let mut taken = 0;
        for (index, (count, nest)) in self.groups.iter().enumerate() {
            let end = (taken + count).min(self.objects.len());
            if end == taken && !(*nest && index > 0) {
                break;
            }
            taken = end;
            groups.push(format!("g{index}"));
        }
        Labels { objects, groups }
    }
}

/// What a batch may name: the scene's labels, new labels and one that is
/// not a valid label.
#[derive(Clone, Debug)]
struct Labels {
    objects: Vec<String>,
    groups: Vec<String>,
}

const FRESH: &[&str] = &["n0", "n1", "n2"];
const INVALID: &str = "Bad Label";

impl Labels {
    fn object(&self) -> BoxedStrategy<String> {
        prop::sample::select(self.objects.clone()).boxed()
    }

    /// Mostly a group the scene has, sometimes a new label.
    fn group(&self) -> BoxedStrategy<String> {
        let fresh = Just("n0".to_owned());
        if self.groups.is_empty() {
            return fresh.boxed();
        }
        prop_oneof![4 => prop::sample::select(self.groups.clone()), 1 => fresh].boxed()
    }

    fn fresh() -> BoxedStrategy<String> {
        prop_oneof![
            8 => prop::sample::select(FRESH).prop_map(str::to_owned),
            1 => Just(INVALID.to_owned()),
        ]
        .boxed()
    }

    /// Mostly a label the scene has, sometimes a new or invalid one.
    fn any(&self) -> BoxedStrategy<String> {
        prop_oneof![6 => self.object(), 2 => self.group(), 1 => Self::fresh()].boxed()
    }

    fn some(&self) -> BoxedStrategy<Vec<String>> {
        prop::collection::vec(self.any(), 1..4).boxed()
    }
}

/// Coordinates, mostly ordinary, sometimes zero, negative or beyond `f32`.
fn number() -> impl Strategy<Value = Value> {
    prop_oneof![
        40 => (-10.0f64..10.0).prop_map(|number| json!((number * 100.0).round() / 100.0)),
        1 => Just(json!(0)),
        1 => Just(json!(-1)),
        1 => Just(json!(1e39)),
    ]
}

fn triple() -> impl Strategy<Value = Value> {
    [number(), number(), number()].prop_map(|values| Value::Array(values.to_vec()))
}

/// A size, mostly positive.
fn size() -> impl Strategy<Value = Value> {
    prop_oneof![
        6 => [0.1f64..3.0, 0.1f64..3.0, 0.1f64..3.0]
            .prop_map(|values| json!(values.map(|value| (value * 100.0).round() / 100.0))),
        1 => triple(),
    ]
}

fn behavior(labels: &Labels) -> impl Strategy<Value = Value> + use<> {
    prop_oneof![
        (labels.any(), number()).prop_map(|(target, lift)| json!({"kind": "open_door_on_enter", "target": target, "lift": lift})),
        (labels.any(), any::<bool>()).prop_map(|(target, interact)| json!({"kind": "activate", "target": target, "on": if interact { "interact" } else { "enter" }})),
        labels.any().prop_map(|arrival| json!({"kind": "enter_scene", "scene": SCENE_FILE, "arrival": arrival})),
    ]
}

/// Insert `value` under `key` when it is present.
fn with(mut op: Value, key: &str, value: Option<Value>) -> Value {
    if let Some(value) = value {
        op[key] = value;
    }
    op
}

/// A set of collision layers as an agent writes it: any subset, in
/// [`crate::CollisionLayer::ALL`] order.
fn blocks() -> impl Strategy<Value = Value> {
    prop::sample::subsequence(&["movement", "bodies", "camera", "projectiles"][..], 0..=4)
        .prop_map(|layers| json!(layers))
}

fn create_object(labels: &Labels) -> impl Strategy<Value = Value> + use<> {
    let id = prop_oneof![4 => Labels::fresh(), 1 => labels.any()];
    (
        id,
        triple(),
        size(),
        prop::option::of(blocks()),
        prop::option::of(behavior(labels)),
        prop::option::of(labels.group()),
    )
        .prop_map(|(id, center, size, blocks, behavior, group)| {
            let op = json!({"op": "create_object", "id": id, "center": center, "size": size});
            let op = with(op, "blocks", blocks);
            let op = with(op, "behavior", behavior);
            with(op, "group", group.map(Value::String))
        })
}

fn set_object(labels: &Labels) -> impl Strategy<Value = Value> + use<> {
    let behavior = prop_oneof![Just(Value::Null), behavior(labels)];
    let role =
        prop::sample::select(&["shack", "wizard"][..]).prop_map(|role| json!({"role": role}));
    (
        labels.object(),
        prop::option::of(triple()),
        prop::option::of(size()),
        prop::option::of(blocks()),
        prop::option::of(behavior),
        prop::option::of(role),
    )
        .prop_map(|(id, center, size, blocks, behavior, properties)| {
            let op = json!({"op": "set_object", "id": id});
            let op = with(op, "center", center);
            let op = with(op, "size", size);
            let op = with(op, "blocks", blocks);
            let op = with(op, "behavior", behavior);
            with(op, "properties", properties)
        })
}

fn grouping(labels: &Labels) -> impl Strategy<Value = Value> + use<> {
    prop_oneof![
        (
            prop::option::of(Labels::fresh()),
            labels.some(),
            prop::option::of(labels.group())
        )
            .prop_map(|(id, members, parent)| {
                let op = json!({"op": "create_group", "members": members});
                with(
                    with(op, "id", id.map(Value::String)),
                    "parent",
                    parent.map(Value::String),
                )
            }),
        (labels.group(), "[A-Za-z ]{0,8}")
            .prop_map(|(id, name)| json!({"op": "set_group", "id": id, "name": name})),
        (labels.some(), prop::option::of(labels.group())).prop_map(
            |(members, group)| json!({"op": "assign", "members": members, "group": group})
        ),
        labels
            .group()
            .prop_map(|group| json!({"op": "ungroup", "group": group})),
        labels
            .group()
            .prop_map(|group| json!({"op": "delete_group", "group": group})),
        (labels.group(), prop::option::of(triple())).prop_map(|(group, offset)| {
            with(
                json!({"op": "duplicate_group", "group": group}),
                "offset",
                offset,
            )
        }),
    ]
}

/// One operation of any kind on a scene with these labels, as JSON.
fn op(labels: &Labels) -> impl Strategy<Value = Value> + use<> {
    prop_oneof![
        3 => create_object(labels),
        3 => set_object(labels),
        2 => labels.object().prop_map(|id| json!({"op": "delete_object", "id": id})),
        2 => (labels.object(), prop::option::of(Labels::fresh()), prop::option::of(triple()))
            .prop_map(|(id, new_id, offset)| {
                let op = json!({"op": "duplicate_object", "id": id});
                with(with(op, "new_id", new_id.map(Value::String)), "offset", offset)
            }),
        4 => grouping(labels),
        1 => (labels.some(), triple())
            .prop_map(|(ids, offset)| json!({"op": "move", "ids": ids, "offset": offset})),
        1 => (labels.some(), number())
            .prop_map(|(ids, yaw)| json!({"op": "rotate", "ids": ids, "yaw_degrees": yaw})),
    ]
}

/// A generated scene and a batch of one to six operations on it.
pub fn scene_and_batch() -> impl Strategy<Value = (SceneSpec, Value)> {
    scene_spec().prop_flat_map(|spec| {
        let labels = spec.labels();
        let batch = prop::collection::vec(op(&labels), 1..7).prop_map(Value::Array);
        (Just(spec), batch)
    })
}

#[test]
fn generated_scenes_load() {
    let spec = SceneSpec {
        objects: vec![(0.5, [1.0, 1.0, 1.0], true); 3],
        door: true,
        gate: true,
        groups: vec![(2, false), (1, true)],
    };
    let scene = crate::Scene::from_json(&spec.text()).expect("the generated scene loads");
    assert_eq!(scene.objects().len(), 7);
    assert_eq!(scene.groups().len(), 2);
}

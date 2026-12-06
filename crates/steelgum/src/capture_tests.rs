use super::*;
use crate::object_properties::PropertyDefinition;

fn interface() -> CaptureInterface {
    CaptureInterface {
        offscreen: true,
        shot_fields: vec![PropertyDefinition::choice(
            "view",
            "View",
            &["first_person", "third_person"],
        )],
        orbit_targets: vec!["feet".into(), "hands".into()],
        motions: vec!["walk".into(), "crouch_walk".into()],
        rigs: Vec::new(),
    }
}

fn plan_error(interface: &CaptureInterface, shots: Value) -> String {
    let Value::Array(shots) = shots else {
        unreachable!("test shots are arrays")
    };
    plan(interface, shots).unwrap_err().to_string()
}

#[test]
fn passes_declared_fields_through_and_asks_for_offscreen() {
    let shots = vec![
        json!({"name": "third", "position": [0, 11], "view": "third_person",
                            "orbit": {"yaw_degrees": 30, "distance": 1.2, "target": "feet"}}),
    ];
    let plan = plan(&interface(), shots).unwrap();
    let list = serde_json::to_value(&plan.list).unwrap();
    assert_eq!(list["kind"], "steelgum.capture-shot-list");
    assert_eq!(list["version"], 2);
    assert_eq!(list["offscreen"], true);
    assert_eq!(list["shots"][0]["view"], "third_person");
    assert_eq!(list["shots"][0]["orbit"]["target"], "feet");
    assert_eq!(list["shots"][0]["position"], json!([0.0, 11.0]));
    assert_eq!(plan.images, vec![PlannedImage::Shot("third".into())]);
    // The runner reads back exactly what the editor wrote.
    let text = serde_json::to_string(&plan.list).unwrap();
    assert_eq!(ShotList::parse(&text, &interface()).unwrap(), plan.list);
}

#[test]
fn names_unknown_and_invalid_game_fields() {
    let interface = interface();
    let unknown = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0], "lens": 2}]),
    );
    assert!(
        unknown.contains("unknown field \"lens\"") && unknown.contains("declares view"),
        "{unknown}"
    );
    let wrong = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0], "view": "top"}]),
    );
    assert!(
        wrong.contains("view is \"top\", but it must be one of first_person, third_person"),
        "{wrong}"
    );
    let target = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0],
                "orbit": {"yaw_degrees": 0, "distance": 1, "target": "elbow"}}]),
    );
    assert!(target.contains("targets: feet, hands"), "{target}");
    let both = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0],
                "orbit": {"yaw_degrees": 0, "distance": 1, "height": 0.2, "focus": [0, 0, 0]}}]),
    );
    assert!(both.contains("one of height, focus or target"), "{both}");
}

#[test]
fn names_a_shot_without_a_position_before_the_game_runs() {
    let missing = plan_error(&interface(), json!([{"name": "start"}]));
    assert!(missing.contains("position"), "{missing}");
}

#[test]
fn expands_a_pose_strip_through_one_cycle() {
    let shots = vec![
        json!({"name": "gait", "position": [0, 11], "stance": "crouch",
                            "pose": {"motion": "crouch_walk", "phase": 0.5, "strip": 4}}),
    ];
    let plan = plan(&interface(), shots).unwrap();
    let listed = &plan.list.shots;
    let phases: Vec<_> = listed
        .iter()
        .map(|shot| shot.fields["pose"]["phase"].as_f64().unwrap())
        .collect();
    assert_eq!(phases, [0.5, 0.75, 0.0, 0.25]);
    assert_eq!(listed[1].name, "gait-2");
    assert_eq!(
        listed[0].wait_frames, 45,
        "the first frame keeps the default wait"
    );
    assert_eq!(u64::from(listed[1].wait_frames), STRIP_WAIT_FRAMES);
    assert!(
        listed
            .iter()
            .all(|shot| shot.stance.as_deref() == Some("crouch"))
    );
    assert_eq!(
        plan.images,
        vec![PlannedImage::Strip {
            name: "gait".into(),
            frames: (1..=4).map(|index| format!("gait-{index}")).collect()
        }]
    );
    let motion = plan_error(
        &interface(),
        json!([{"name": "a", "position": [0, 0], "pose": {"motion": "swim"}}]),
    );
    assert!(motion.contains("motions: walk, crouch_walk"), "{motion}");
    let clash = plan_error(
        &interface(),
        json!([{"name": "a", "position": [0, 0], "pose": {"motion": "walk", "strip": 2}},
               {"name": "a-1", "position": [0, 0]}]),
    );
    assert!(clash.contains("\"a-1\" is used twice"), "{clash}");
}

#[test]
fn a_shot_names_one_of_the_project_camera_rigs() {
    let mut interface = interface();
    let none = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0], "rig": "overview"}]),
    );
    assert!(none.contains("has no camera profile"), "{none}");
    interface.rigs = vec!["first_person".into(), "overview".into()];
    let shots = vec![json!({"name": "a", "position": [0, 0], "rig": "overview"})];
    assert!(plan(&interface, shots).is_ok());
    let unknown = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0], "rig": "drone"}]),
    );
    assert!(
        unknown.contains("camera rigs: first_person, overview"),
        "{unknown}"
    );
}

#[test]
fn a_shot_shows_an_orbit_rig_from_its_rig_orbit() {
    let mut interface = interface();
    interface.rigs = vec!["inspect".into()];
    let view = json!({"yaw_degrees": 120, "pitch_degrees": 10, "distance": 1.5, "center_offset": [0, 0.9, 0]});
    let shot = json!({"name": "a", "position": [0, 0], "rig": "inspect", "rig_orbit": view});
    assert!(plan(&interface, vec![shot]).is_ok());
    let alone = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0], "rig_orbit": view}]),
    );
    assert!(alone.contains("rig_orbit needs a rig"), "{alone}");
    let unknown = plan_error(
        &interface,
        json!([{"name": "a", "position": [0, 0], "rig": "inspect",
                "rig_orbit": {"yaw_degrees": 0, "pitch_degrees": 0, "range": 2}}]),
    );
    assert!(unknown.contains("rig_orbit must be"), "{unknown}");
}

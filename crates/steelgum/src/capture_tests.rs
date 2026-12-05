use super::*;

fn interface() -> CaptureInterface {
    CaptureInterface::parse(
        r#"{"version": 2, "offscreen": true,
            "shot_fields": [{"id": "view", "label": "View", "kind": "choice",
                             "choices": ["first_person", "third_person"]}],
            "orbit_targets": ["feet", "hands"],
            "motions": ["walk", "crouch_walk"]}"#,
    )
    .unwrap()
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
    let plan = plan(&interface(), shots.clone()).unwrap();
    assert_eq!(
        plan.list,
        json!({"version": 2, "offscreen": true, "shots": shots})
    );
    assert_eq!(plan.images, vec![PlannedImage::Shot("third".into())]);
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
    let listed = plan.list["shots"].as_array().unwrap();
    let phases: Vec<_> = listed
        .iter()
        .map(|shot| shot["pose"]["phase"].as_f64().unwrap())
        .collect();
    assert_eq!(phases, [0.5, 0.75, 0.0, 0.25]);
    assert_eq!(listed[1]["name"], "gait-2");
    assert_eq!(listed[0].get("wait_frames"), None);
    assert_eq!(listed[1]["wait_frames"], STRIP_WAIT_FRAMES);
    assert!(listed.iter().all(|shot| shot["stance"] == "crouch"));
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
fn a_version_1_runner_gets_its_shots_unchanged_or_a_named_refusal() {
    let old = CaptureInterface::version_1();
    let shots = vec![json!({"name": "a", "position": [0, 0], "view": "third_person"})];
    let plan = plan(&old, shots.clone()).unwrap();
    assert_eq!(plan.list, json!({"version": 1, "shots": shots}));
    let pose = plan_error(
        &old,
        json!([{"name": "a", "position": [0, 0], "pose": {"motion": "walk"}}]),
    );
    assert!(
        pose.contains("pose needs runner capture interface version 2"),
        "{pose}"
    );
}

#[test]
fn rejects_an_interface_that_redefines_engine_fields() {
    let error = CaptureInterface::parse(
        r#"{"version": 2, "shot_fields": [{"id": "stance", "label": "Stance", "kind": "flag"}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("\"stance\""), "{error}");
    let version = CaptureInterface::parse(r#"{"version": 3}"#)
        .unwrap_err()
        .to_string();
    assert!(version.contains("version 3"), "{version}");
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
    let version_1 = plan_error(
        &CaptureInterface::version_1(),
        json!([{"name": "a", "position": [0, 0], "rig": "overview"}]),
    );
    assert!(
        version_1.contains("rig needs runner capture interface version 2"),
        "{version_1}"
    );
    let declared = CaptureInterface::parse(
        r#"{"version": 2, "shot_fields": [{"id": "rig", "label": "Rig", "kind": "flag"}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(declared.contains("\"rig\""), "{declared}");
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
    let version_1 = plan_error(
        &CaptureInterface::version_1(),
        json!([{"name": "a", "position": [0, 0], "rig_orbit": view}]),
    );
    assert!(
        version_1.contains("rig_orbit needs runner capture interface version 2"),
        "{version_1}"
    );
}

use super::*;
use crate::subject::Subject;
use crate::{Scene, SceneError};

const STEP: f32 = 0.02;

fn scene(door_mover: &str, plate_behavior: &str) -> String {
    format!(
        r#"{{"version": 6, "objects": [
          {{"id": "door", "center": [0, 1, 0], "size": [2, 2, 0.2], "color": [1, 1, 1], "solid": true,
            "mover": {door_mover}}},
          {{"id": "plate", "center": [0, 0.05, 3], "size": [1, 0.1, 1], "color": [1, 1, 1], "solid": false,
            "behavior": {plate_behavior}}}
        ]}}"#
    )
}

fn door_scene(wait: &str) -> Scene {
    crate::scene_fixture::load(&scene(
        &format!(
            r#"{{"kind": "door", "axis": "y", "distance": 2, "speed": 4, "easing": "linear"{wait}}}"#
        ),
        r#"{"kind": "activate", "target": "door", "on": "enter"}"#,
    ))
    .unwrap()
}

fn at(position: [f32; 3]) -> Subject {
    Subject {
        center: position,
        half_extents: [0.3, 0.5, 0.3],
        facing: [0., 0., -1.],
    }
}

fn run(logic: &mut Logic, subject: &Subject, steps: usize) -> Vec<LogicEvent> {
    (0..steps)
        .flat_map(|_| logic.step(STEP, Some(subject), &[]))
        .collect()
}

#[test]
fn a_plate_opens_a_door_which_closes_after_its_wait() {
    let scene = door_scene(r#", "wait": 1"#);
    let mut logic = Logic::new(&scene).unwrap();
    let on_plate = at([0., 0.5, 3.]);
    let events = logic.step(STEP, Some(&on_plate), &[]);
    assert_eq!(
        events,
        [LogicEvent::TriggerActivated {
            trigger: "plate".into(),
            target: "door".into()
        }]
    );
    assert_eq!(logic.phases()["door"], MoverPhase::Opening);
    assert_eq!(logic.occupied_triggers(), ["plate"]);
    // Two metres at four metres a second: 25 steps of 20 ms.
    let events = run(&mut logic, &on_plate, 24);
    assert_eq!(
        events,
        [LogicEvent::MoverOpened {
            mover: "door".into()
        }]
    );
    assert_eq!(logic.center("door"), Some([0., 3., 0.]));

    let away = at([3., 0.5, 3.]);
    run(&mut logic, &away, 49);
    assert_eq!(logic.phases()["door"], MoverPhase::Open, "waits a second");
    run(&mut logic, &away, 3);
    assert_eq!(logic.phases()["door"], MoverPhase::Closing);
    let events = run(&mut logic, &away, 30);
    assert!(events.contains(&LogicEvent::MoverClosed {
        mover: "door".into()
    }));
    assert_eq!(logic.center("door"), Some([0., 1., 0.]));
}

#[test]
fn a_door_never_closes_on_the_subject_in_its_way() {
    let scene = door_scene(r#", "wait": 0"#);
    let mut logic = Logic::new(&scene).unwrap();
    run(&mut logic, &at([0., 0.5, 3.]), 30);
    assert_eq!(logic.phases()["door"], MoverPhase::Open);
    let in_doorway = at([0., 0.5, 0.]);
    run(&mut logic, &in_doorway, 20);
    assert_eq!(logic.phases()["door"], MoverPhase::Open);
    run(&mut logic, &at([0., 0.5, -3.]), 2);
    assert_eq!(logic.phases()["door"], MoverPhase::Closing);
    // Stepping back under a closing door opens it again.
    run(&mut logic, &in_doorway, 1);
    assert_eq!(logic.phases()["door"], MoverPhase::Opening);
}

#[test]
fn a_door_without_a_wait_stays_open() {
    let scene = door_scene("");
    let mut logic = Logic::new(&scene).unwrap();
    run(&mut logic, &at([0., 0.5, 3.]), 30);
    run(&mut logic, &at([5., 0.5, 5.]), 500);
    assert_eq!(logic.phases()["door"], MoverPhase::Open);
}

#[test]
fn smooth_easing_eases_the_travel() {
    assert_eq!(Easing::Smooth.apply(0.5), 0.5);
    assert!(Easing::Smooth.apply(0.1) < 0.1);
    assert!(Easing::Smooth.apply(0.9) > 0.9);
    assert_eq!(Easing::Linear.apply(2.), 1.);
}

#[test]
fn an_interaction_toggles_a_lift_and_its_rotated_axis_is_followed() {
    let scene = crate::scene_fixture::load(
        r#"{"version": 6, "objects": [
          {"id": "lift", "center": [0, 0, 0], "size": [2, 0.2, 2], "color": [1, 1, 1], "solid": true,
           "rotation": [0, 90, 0],
           "mover": {"kind": "lift", "axis": "x", "distance": 3, "speed": 300, "easing": "smooth"}},
          {"id": "lever", "center": [2, 1, 0], "size": [0.2, 0.5, 0.2], "color": [1, 1, 1], "solid": true,
           "interactable": {"action": "interact", "prompt": "Pull lever", "radius": 1},
           "behavior": {"kind": "activate", "target": "lift", "on": "interact"}}
        ]}"#,
    )
    .unwrap();
    let mut logic = Logic::new(&scene).unwrap();
    let lever = ["lever".to_owned()];
    logic.step(STEP, None, &lever);
    let [x, y, z] = logic.center("lift").unwrap();
    // A yaw of 90 degrees turns the object's X axis to world -Z.
    assert!(
        x.abs() < 1e-5 && y == 0. && (z + 3.).abs() < 1e-5,
        "{x} {y} {z}"
    );
    assert_eq!(logic.phases()["lift"], MoverPhase::Open);
    logic.step(STEP, None, &lever);
    assert_eq!(logic.phases()["lift"], MoverPhase::Closed);
}

#[test]
fn a_slider_without_triggers_shuttles_and_pauses_at_each_end() {
    let scene = crate::scene_fixture::load(
        r#"{"version": 6, "objects": [
          {"id": "platform", "center": [0, 0, 0], "size": [2, 0.2, 2], "color": [1, 1, 1], "solid": true,
           "mover": {"kind": "slider", "axis": "z", "distance": -1, "speed": 10, "easing": "linear", "wait": 0.1}}
        ]}"#,
    )
    .unwrap();
    let mut logic = Logic::new(&scene).unwrap();
    let mut phases = Vec::new();
    for _ in 0..30 {
        logic.step(STEP, None, &[]);
        phases.push(logic.phases()["platform"]);
    }
    assert_eq!(phases[0], MoverPhase::Closed, "pauses before setting off");
    assert!(phases.contains(&MoverPhase::Open));
    assert!(phases.contains(&MoverPhase::Closing));
    assert_eq!(logic.position(&scene.objects()[0])[1], 0.);
}

#[test]
fn an_open_door_on_enter_trigger_lifts_its_door_at_once_and_only_once() {
    let scene = crate::scene_fixture::load(
        r#"{"version": 1, "objects": [
          {"id": "door", "center": [0, 1, 0], "size": [2, 2, 0.2], "color": [1, 1, 1], "solid": true},
          {"id": "plate", "center": [0, 0.05, 3], "size": [1, 0.1, 1], "color": [1, 1, 1], "solid": false,
           "behavior": {"kind": "open_door_on_enter", "target": "door", "lift": 2.5}}
        ]}"#,
    )
    .unwrap();
    let mut logic = Logic::new(&scene).unwrap();
    let events = logic.step(STEP, Some(&at([0., 0.5, 3.])), &[]);
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(logic.center("door"), Some([0., 3.5, 0.]));
    logic.step(STEP, Some(&at([5., 0.5, 5.])), &[]);
    let again = logic.step(STEP, Some(&at([0., 0.5, 3.])), &[]);
    assert!(again.is_empty(), "{again:?}");
}

fn problems(text: &str) -> Vec<String> {
    match crate::scene_fixture::load(text) {
        Err(SceneError::Problems(problems)) => problems.iter().map(ToString::to_string).collect(),
        other => panic!("expected problems, got {other:?}"),
    }
}

#[test]
fn invalid_movers_and_triggers_are_reported_at_their_pointers() {
    let found = problems(&scene(
        r#"{"kind": "door", "axis": "y", "distance": 0, "speed": -1, "easing": "linear", "wait": -2}"#,
        r#"{"kind": "activate", "target": "plate", "on": "interact"}"#,
    ));
    assert_eq!(
        found,
        [
            "/objects/0/mover/distance: must be a non-zero number of metres up to 1000 either way",
            "/objects/0/mover/speed: must be a positive number of metres per second up to 1000",
            "/objects/0/mover/wait: must be from 0 to 3600 seconds",
            "/objects/1/behavior/target: must name another object",
            "/objects/1/behavior/on: an interact trigger needs an interactable on the same object",
        ]
    );
    // The migration refuses a label the scene lacks, so the dangling
    // target is a UUID no object has.
    let nothing = crate::scene_fixture::object("scene.json", "nothing");
    let text = crate::scene_fixture::upgrade(
        &scene(
            r#"{"kind": "lift", "axis": "y", "distance": 1, "speed": 1, "easing": "linear"}"#,
            r#"{"kind": "activate", "target": "door", "on": "enter"}"#,
        ),
        "scene.json",
    )
    .replacen(
        &format!(
            r#""target": "{}""#,
            crate::scene_fixture::object("scene.json", "door")
        ),
        &format!(r#""target": "{nothing}""#),
        1,
    );
    let missing = match Scene::from_json(&text) {
        Err(SceneError::Problems(problems)) => {
            problems.iter().map(ToString::to_string).collect::<Vec<_>>()
        }
        other => panic!("expected problems, got {other:?}"),
    };
    assert_eq!(
        missing,
        [format!(
            "/objects/1/behavior/target: {nothing} is not the UUID of an object in this scene"
        )]
    );
}

#[test]
fn a_placed_trigger_fires_where_the_game_put_it() {
    let scene = door_scene("");
    let mut logic = Logic::new(&scene).unwrap();
    // The game carries the plate 4 m east, as on the back of a vehicle.
    let carried = Pose {
        center: [4., 0.05, 3.],
        rotation: None,
    };
    logic.place("plate", carried).unwrap();
    assert_eq!(
        logic.position(scene.object("plate").unwrap()),
        carried.center
    );
    assert!(logic.step(STEP, Some(&at([0., 0.5, 3.])), &[]).is_empty());
    let events = logic.step(STEP, Some(&at([4., 0.5, 3.])), &[]);
    assert_eq!(
        events,
        [LogicEvent::TriggerActivated {
            trigger: "plate".into(),
            target: "door".into()
        }]
    );
    let moved: Vec<_> = logic.poses().map(|(id, _)| id).collect();
    assert_eq!(moved, ["door", "plate"]);
}

#[test]
fn a_placed_trigger_turns_with_its_rotation() {
    let scene = crate::scene_fixture::load(
        r#"{"version": 6, "objects": [
          {"id": "door", "center": [0, 1, 0], "size": [2, 2, 0.2], "color": [1, 1, 1], "solid": true,
           "mover": {"kind": "door", "axis": "y", "distance": 2, "speed": 4, "easing": "linear"}},
          {"id": "strip", "center": [0, 0.05, 3], "size": [3, 0.1, 0.4], "color": [1, 1, 1], "solid": false,
           "behavior": {"kind": "activate", "target": "door", "on": "enter"}}
        ]}"#,
    )
    .unwrap();
    let mut logic = Logic::new(&scene).unwrap();
    let turned = Pose {
        center: [0., 0.05, 3.],
        rotation: Some([0., 90., 0.]),
    };
    logic.place("strip", turned).unwrap();
    // Turned a quarter, the 3 m strip runs north to south, so 1.2 m east
    // misses it and 1.2 m north stands on it.
    assert!(logic.step(STEP, Some(&at([1.2, 0.5, 3.])), &[]).is_empty());
    assert_eq!(logic.step(STEP, Some(&at([0., 0.5, 1.8])), &[]).len(), 1);
}

#[test]
fn movers_structure_pieces_and_unknown_objects_cannot_be_placed() {
    let scene = door_scene("");
    let mut logic = Logic::new(&scene).unwrap();
    let pose = Pose {
        center: [1., 1., 1.],
        rotation: None,
    };
    assert_eq!(
        logic.place("door", pose),
        Err(PlaceError::MoverDriven("door".into()))
    );
    assert_eq!(
        logic.place("ghost", pose),
        Err(PlaceError::UnknownObject("ghost".into()))
    );
    let broken = Pose {
        center: [f32::NAN, 0., 0.],
        rotation: None,
    };
    assert_eq!(
        logic.place("plate", broken),
        Err(PlaceError::NotFinite("plate".into()))
    );
    assert_eq!(logic.center("door"), Some([0., 1., 0.]));

    let shack = crate::scene_fixture::load(
        r#"{"version": 6,
          "groups": [{"id": "shack", "name": "Shack", "members": ["post", "beam"],
                      "structure": {"density": 1, "glue": 1}}],
          "objects": [
            {"id": "post", "center": [0, 1, 0], "size": [0.2, 2, 0.2], "color": [1, 1, 1], "solid": true},
            {"id": "beam", "center": [0.5, 2.1, 0], "size": [1.2, 0.2, 0.2], "color": [1, 1, 1], "solid": true}
          ]}"#,
    )
    .unwrap();
    assert_eq!(
        Logic::new(&shack).unwrap().place("post", pose),
        Err(PlaceError::StructurePiece("post".into()))
    );
}

#[test]
fn opening_a_door_changes_the_layers_it_blocks_until_it_closes() {
    use crate::{CollisionLayer, CollisionLayers};
    let scene = door_scene("");
    let door = scene.object("door").unwrap();
    let mut logic = Logic::new(&scene).unwrap();
    assert_eq!(logic.blocks(door), CollisionLayers::ALL, "authored layers");
    assert_eq!(logic.changed_blocks().count(), 0);
    // A game opens the door: it stops blocking movement but still stops shots.
    let open = CollisionLayers::of(&[CollisionLayer::Projectiles]);
    logic.set_blocks("door", open).unwrap();
    assert_eq!(logic.blocks(door), open);
    assert!(!logic.blocks(door).contains(CollisionLayer::Movement));
    assert_eq!(logic.changed_blocks().collect::<Vec<_>>(), [("door", open)]);
    // Stepping keeps the change, and closing restores every layer.
    run(&mut logic, &at([0., 0.5, 10.]), 5);
    assert_eq!(logic.blocks(door), open);
    logic.set_blocks("door", CollisionLayers::ALL).unwrap();
    assert_eq!(logic.blocks(door), CollisionLayers::ALL);
    assert_eq!(
        logic.set_blocks("nowhere", CollisionLayers::NONE),
        Err(BlocksError::UnknownObject("nowhere".into()))
    );
}

#[test]
fn a_structure_piece_keeps_blocking_movement() {
    let scene = crate::scene_fixture::load(
        r#"{"version": 6, "groups": [{"id": "shed", "name": "Shed", "members": ["wall"], "structure": {"density": 1, "glue": 1}}],
          "objects": [
            {"id": "ground", "center": [0, -0.5, 0], "size": [10, 1, 10], "color": [1, 1, 1], "solid": true},
            {"id": "wall", "center": [0, 1, 0], "size": [2, 2, 0.2], "color": [1, 1, 1], "solid": true}
          ]}"#,
    )
    .unwrap();
    let mut logic = Logic::new(&scene).unwrap();
    assert_eq!(
        logic.set_blocks("wall", crate::CollisionLayers::NONE),
        Err(BlocksError::StructurePiece("wall".into()))
    );
    logic
        .set_blocks(
            "wall",
            crate::CollisionLayers::of(&[crate::CollisionLayer::Movement]),
        )
        .unwrap();
}

use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::logic::Logic;
use crate::subject::Subject;
use crate::{Scene, SceneError};

const STEP: Duration = Duration::from_millis(20);

fn scene(lever: &str) -> Scene {
    crate::scene_fixture::load(&format!(
        r#"{{"version": 6, "objects": [
          {{"id": "lever", "center": [0, 1, -2], "size": [0.2, 0.4, 0.2], "color": [1, 1, 1], "solid": true,
            "interactable": {lever}}},
          {{"id": "bell", "center": [0, 1, -3], "size": [0.2, 0.4, 0.2], "color": [1, 1, 1], "solid": true,
            "interactable": {{"action": "use", "prompt": "Ring bell", "radius": 3}}}}
        ]}}"#
    ))
    .unwrap()
}

/// The UUID the migration gives the fixture project's input action `label`.
fn action_uuid(label: &str) -> crate::identity::Uuid {
    crate::identity::Uuid::derive(crate::scene_fixture::project(), "input_action", None, label)
}

fn subject(center: [f32; 3], facing: [f32; 3]) -> Subject {
    Subject {
        center,
        half_extents: [0.3, 0.9, 0.3],
        facing,
    }
}

struct Run {
    interactions: Interactions,
    logic: Logic,
}

impl Run {
    fn new(scene: &Scene) -> Self {
        Self {
            interactions: Interactions::new(scene),
            logic: Logic::new(scene).unwrap(),
        }
    }

    fn step(&mut self, subject: &Subject, pressed: &[&str], state: &Value) -> Option<Interacted> {
        self.step_by(STEP, subject, pressed, state)
    }

    fn step_by(
        &mut self,
        step: Duration,
        subject: &Subject,
        pressed: &[&str],
        state: &Value,
    ) -> Option<Interacted> {
        self.interactions.step(
            step,
            Some(subject),
            &self.logic,
            |action| pressed.iter().any(|label| action_uuid(label) == action),
            |key| state.get(key).cloned(),
        )
    }

    fn available(&self) -> Option<&str> {
        self.interactions
            .available()
            .map(|available| available.object.as_str())
    }
}

const LEVER: &str = r#"{"action": "use", "prompt": "Pull lever", "radius": 1, "cone_degrees": 45}"#;

#[test]
fn the_nearest_interactable_in_reach_and_in_view_is_available() {
    let scene = scene(LEVER);
    let mut run = Run::new(&scene);
    let none = json!({});
    let ahead = [0., 0., -1.];
    // Too far for the lever: only the bell, three metres of reach, remains.
    run.step(&subject([0., 1., -0.5], ahead), &[], &none);
    assert_eq!(run.available(), Some("bell"));
    run.step(&subject([0., 1., -1.], ahead), &[], &none);
    assert_eq!(run.available(), Some("lever"));
    assert_eq!(
        run.interactions.available().unwrap().prompt,
        "Pull lever".to_owned()
    );
    // Facing away puts the lever outside its 45 degree cone.
    run.step(&subject([0., 1., -1.], [1., 0., 0.]), &[], &none);
    assert_eq!(run.available(), Some("bell"));
    run.step(&subject([0., 1., 10.], ahead), &[], &none);
    assert_eq!(run.available(), None);
}

#[test]
fn a_press_uses_it_once_until_the_action_is_released() {
    let scene = scene(LEVER);
    let mut run = Run::new(&scene);
    let none = json!({});
    let near = subject([0., 1., -1.], [0., 0., -1.]);
    assert_eq!(
        run.step(&near, &["use"], &none),
        Some(Interacted {
            object: "lever".into(),
            action: action_uuid("use")
        })
    );
    assert_eq!(run.step(&near, &["use"], &none), None, "still held");
    assert_eq!(run.step(&near, &[], &none), None);
    assert!(run.step(&near, &["use"], &none).is_some());
    // Walking into reach with the action already held does not use it.
    let far = subject([0., 1., 10.], [0., 0., -1.]);
    run.step(&far, &["use"], &none);
    assert_eq!(run.step(&near, &["use"], &none), None);
}

#[test]
fn a_hold_completes_after_its_seconds_and_resets_when_released() {
    let scene = scene(r#"{"action": "use", "prompt": "Board", "radius": 1, "hold_seconds": 0.1}"#);
    let mut run = Run::new(&scene);
    let none = json!({});
    let near = subject([0., 1., -1.], [0., 0., -1.]);
    for _ in 0..3 {
        assert_eq!(run.step(&near, &["use"], &none), None);
    }
    assert_eq!(run.interactions.progress(), Some(0.6), "3 of 5 ticks");
    run.step(&near, &[], &none);
    assert_eq!(run.interactions.progress(), None, "released");
    let used = (0..8)
        .filter_map(|_| run.step(&near, &["use"], &none))
        .count();
    assert_eq!(used, 1);
}

/// Hold the lever's action for `ticks` fixed ticks of `step`, then report
/// whether the last tick used it and whether any earlier one did.
fn hold_for(hold_seconds: f32, step: Duration, ticks: u32) -> (bool, bool) {
    let scene = scene(&format!(
        r#"{{"action": "use", "prompt": "Drill", "radius": 1, "hold_seconds": {hold_seconds}}}"#
    ));
    let mut run = Run::new(&scene);
    let none = json!({});
    let near = subject([0., 1., -1.], [0., 0., -1.]);
    let early = (1..ticks).any(|_| run.step_by(step, &near, &["use"], &none).is_some());
    let last = run.step_by(step, &near, &["use"], &none).is_some();
    (last, early)
}

#[test]
fn a_hold_of_exactly_its_seconds_completes_on_its_last_tick() {
    // 180 ticks of 1/60 s sum to 2.9999987 s in f32, so a hold timed by
    // adding seconds never reached 3 s. Counting ticks does.
    for step in [
        Duration::from_secs_f64(1. / 60.),
        Duration::from_secs_f32(1. / 60.),
    ] {
        assert_eq!(hold_for(3., step, 180), (true, false), "{step:?}");
        assert_eq!(hold_for(3., step, 179), (false, false), "{step:?}");
    }
    assert_eq!(hold_for(0.1, STEP, 5), (true, false));
    assert_eq!(hold_for(0.1, STEP, 4), (false, false));
    // A hold between ticks rounds up to the next whole tick.
    assert_eq!(hold_for(0.11, STEP, 6), (true, false));
    assert_eq!(hold_for(0.11, STEP, 5), (false, false));
}

#[test]
fn hold_ticks_round_up_except_for_whole_quotients() {
    use super::runtime::hold_ticks;
    let sixtieth = Duration::from_secs_f64(1. / 60.);
    assert_eq!(hold_ticks(3., sixtieth), 180);
    assert_eq!(hold_ticks(0.5, sixtieth), 30);
    assert_eq!(hold_ticks(0.1, STEP), 5);
    assert_eq!(hold_ticks(0.101, STEP), 6);
    assert_eq!(hold_ticks(0.001, STEP), 1, "at least one tick");
}

#[test]
fn a_required_state_must_hold() {
    let scene = scene(
        r#"{"action": "use", "prompt": "Start", "radius": 1, "requires": {"state": "power.on", "equals": true}}"#,
    );
    let mut run = Run::new(&scene);
    let near = subject([0., 1., -1.], [0., 0., -1.]);
    run.step(&near, &[], &json!({"power.on": false}));
    assert_eq!(run.available(), Some("bell"));
    run.step(&near, &[], &json!({"power.on": true}));
    assert_eq!(run.available(), Some("lever"));
}

#[test]
fn invalid_interactables_are_reported_at_their_pointers() {
    let text = r#"{"version": 6, "objects": [
      {"id": "lever", "center": [0, 1, -2], "size": [0.2, 0.4, 0.2], "color": [1, 1, 1], "solid": true,
       "interactable": {"action": "use", "prompt": "", "radius": 0, "cone_degrees": 270,
                        "hold_seconds": -1, "requires": {"state": "Power", "equals": 1}}}]}"#;
    let Err(SceneError::Problems(problems)) = crate::scene_fixture::load(text) else {
        panic!("expected problems");
    };
    let pointers: Vec<&str> = problems
        .iter()
        .map(|problem| problem.pointer.as_str())
        .collect();
    assert_eq!(
        pointers,
        [
            "/objects/0/interactable/prompt",
            "/objects/0/interactable/radius",
            "/objects/0/interactable/cone_degrees",
            "/objects/0/interactable/hold_seconds",
            "/objects/0/interactable/requires/state",
        ]
    );
}

#[test]
fn actions_and_requirements_are_checked_against_the_game() {
    let scene = scene(
        r#"{"action": "pull", "prompt": "Pull", "radius": 1, "requires": {"state": "power.on", "equals": 3}}"#,
    );
    let input: crate::input::InputConfig = serde_json::from_value(json!({
        "contexts": [{"id": "play", "uuid": "01900000-0000-7000-8000-0000000000c1", "label": "Play"}],
        "actions": [{"id": "use", "uuid": action_uuid("use"), "label": "Use",
            "context": "01900000-0000-7000-8000-0000000000c1", "bindings": ["KeyE"], "mode": "hold"}]
    }))
    .unwrap();
    let problems = check_actions(&scene, &input);
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].pointer, "/objects/0/interactable/action");

    const POWER: crate::declaration::StateKey<bool> =
        crate::declaration::StateKey::new("power.on", "");
    let declaration = crate::declaration::DeclarationBuilder::default()
        .state(POWER)
        .build()
        .unwrap();
    let problems = check_requirements(&scene, &declaration);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0]
            .pointer
            .starts_with("/objects/0/interactable/requires/equals"),
        "{problems:?}"
    );
    let empty = crate::declaration::DeclarationBuilder::default()
        .build()
        .unwrap();
    assert_eq!(
        check_requirements(&scene, &empty)[0].pointer,
        "/objects/0/interactable/requires/state"
    );
}

#[test]
fn the_schemas_and_engine_state_keys_fit_steelgum_s_schema_checker() {
    for schema in [Interactable::schema(), crate::logic::Mover::schema()] {
        crate::json_schema::check_schema(&schema).unwrap();
    }
    crate::declaration::DeclarationBuilder::default()
        .state(AVAILABLE_STATE)
        .state(PROGRESS_STATE)
        .state(crate::logic::MOVERS_STATE)
        .state(crate::logic::TRIGGERS_STATE)
        .build()
        .unwrap();
}

/// A thin floor pad with 0.35 m of reach across the floor.
fn floor_pad() -> Scene {
    crate::scene_fixture::load(
        r#"{"version": 6, "objects": [
          {"id": "pad", "center": [0, 0.035, 0], "size": [1, 0.07, 1], "color": [1, 1, 1], "solid": false,
            "interactable": {"action": "use", "prompt": "Open arsenal", "radius": 0.35}}
        ]}"#,
    )
    .unwrap()
}

fn body(center: [f32; 3], half_extents: [f32; 3]) -> Subject {
    Subject {
        center,
        half_extents,
        facing: [-1., 0., 0.],
    }
}

#[test]
fn reach_runs_from_the_body_s_box_whatever_its_stance() {
    let scene = floor_pad();
    let mut run = Run::new(&scene);
    let none = json!({});
    let standing = |x: f32| body([x, 0.9, 0.], [0.3, 0.9, 0.3]);
    let prone = |x: f32| body([x, 0.15, 0.], [0.9, 0.15, 0.3]);
    // The standing body's side is 0.3 m of floor from the pad's edge.
    run.step(&standing(1.1), &[], &none);
    assert_eq!(run.available(), Some("pad"));
    run.step(&standing(1.2), &[], &none);
    assert_eq!(run.available(), None, "0.4 m of floor is out of reach");
    // Lying along X, the prone body's feet reach the same floor distance.
    run.step(&prone(1.7), &[], &none);
    assert_eq!(run.available(), Some("pad"));
    run.step(&prone(1.8), &[], &none);
    assert_eq!(run.available(), None);
    let pad = scene.object("pad").unwrap();
    let pose = crate::logic::Pose::authored(pad);
    assert!((standing(1.1).distance_to(pad, pose) - 0.3).abs() < 1e-5);
    assert!((prone(1.7).distance_to(pad, pose) - 0.3).abs() < 1e-5);
    assert_eq!(standing(0.).distance_to(pad, pose), 0.);
}

#[test]
fn an_interactable_follows_the_object_the_game_moves() {
    let scene = floor_pad();
    let mut run = Run::new(&scene);
    let none = json!({});
    let player = body([10.9, 0.9, 0.], [0.3, 0.9, 0.3]);
    run.step(&player, &[], &none);
    assert_eq!(run.available(), None);
    let driven = crate::logic::Pose {
        center: [10., 0.035, 0.],
        rotation: Some([0., 45., 0.]),
    };
    run.logic.place("pad", driven).unwrap();
    run.step(&player, &[], &none);
    assert_eq!(run.available(), Some("pad"));
}

#[test]
fn prompts_name_the_key_and_a_hold() {
    use crate::project::prompt_text;
    assert_eq!(prompt_text("E", "Pull lever", false), "[E]  Pull lever");
    assert_eq!(prompt_text("F", "Board", true), "Hold [F]  Board");
}

use serde_json::json;

use super::*;
use crate::declaration::{DeclarationBuilder, StateKey};
use crate::playtest::report::SceneTransition;

fn declaration() -> GameDeclaration {
    DeclarationBuilder::default()
        .state(StateKey::<[f32; 3]>::new("player.position", ""))
        .state(StateKey::<bool>::new("door.open", ""))
        .state(StateKey::<u32>::new("doors-opened", ""))
        .build()
        .unwrap()
}

const ROOM: &str = "01900000-0000-7000-8000-0000000000e1";
const SCENE_A: &str = "01900000-0000-7000-8000-0000000000e2";
const SCENE_B: &str = "01900000-0000-7000-8000-0000000000e3";
const DOOR: &str = "01900000-0000-7000-8000-0000000000d1";
const GATE: &str = "01900000-0000-7000-8000-0000000000d2";
const EXIT: &str = "01900000-0000-7000-8000-0000000000d3";
const START: &str = "01900000-0000-7000-8000-0000000000d4";

fn uuid(text: &str) -> Uuid {
    Uuid::parse(text).unwrap()
}

/// The scenes and objects the test routes name.
fn names() -> RouteNames {
    let mut names = RouteNames::default();
    names.add_scene(uuid(ROOM), "scenes/room.json".into());
    names.add_scene(uuid(SCENE_A), "scenes/a.json".into());
    names.add_scene(uuid(SCENE_B), "scenes/b.json".into());
    names.add_object(uuid(DOOR), "scenes/room.json".into(), "door".into());
    names.add_object(uuid(GATE), "scenes/room.json".into(), "gate".into());
    names.add_object(uuid(EXIT), "scenes/a.json".into(), "exit".into());
    names.add_object(uuid(START), "scenes/b.json".into(), "start".into());
    names
}

fn route(text: &str) -> ScriptedRoute {
    ScriptedRoute::parse(text).unwrap()
}

fn expectation(value: serde_json::Value) -> Expectation {
    serde_json::from_value(value).unwrap()
}

/// Evaluate a state expectation against one published value, or none.
fn on_state(
    expectation: &Expectation,
    observed: Option<&serde_json::Value>,
    tick: Option<u32>,
) -> Assertion {
    let mut state = Map::new();
    if let (Some(key), Some(value)) = (&expectation.state, observed) {
        state.insert(key.clone(), value.clone());
    }
    expectation.evaluate(&state, &[], tick, &names())
}

#[test]
fn state_assertions_pass_and_fail_with_what_they_saw() {
    let open = expectation(json!({"state": "door.open", "equals": true}));
    let passed = on_state(&open, Some(&json!(true)), None);
    assert!(passed.passed);
    assert_eq!(passed.id, "door.open");
    assert_eq!(passed.state.as_deref(), Some("door.open"));
    let failed = on_state(&open, Some(&json!(false)), Some(45));
    assert!(!failed.passed);
    assert_eq!(failed.id, "door.open@45");
    assert_eq!(failed.tick, Some(45));
    assert_eq!(failed.observed, Some(json!(false)));
    assert_eq!(
        failed.detail,
        "Expected door.open to equal true. Observed false."
    );
    let missing = on_state(&open, None, None);
    assert!(!missing.passed);
    assert!(missing.detail.contains("nothing published"));
}

#[test]
fn numbers_compare_by_range_tolerance_and_distance() {
    let near = expectation(
        json!({"state": "player.position", "near": [0.0, 0.5, -4.0], "within": 0.25,
               "label": "Reach the door", "object": DOOR}),
    );
    let close = on_state(&near, Some(&json!([0.1, 0.5, -3.9])), None);
    assert!(close.passed);
    assert_eq!(close.label, "Reach the door");
    assert_eq!(close.object.as_deref(), Some("door"));
    assert!(!on_state(&near, Some(&json!([0.3, 0.5, -3.8])), None).passed);
    let range = expectation(json!({"state": "doors-opened", "at_least": 1, "at_most": 2}));
    assert!(on_state(&range, Some(&json!(2)), None).passed);
    assert!(!on_state(&range, Some(&json!(3)), None).passed);
    // An f32 the game published equals the decimal the route wrote.
    let equals = expectation(json!({"state": "player.position", "equals": [0.1, 0.5, -4.0]}));
    let published = serde_json::to_value([0.1_f32, 0.5, -4.0]).unwrap();
    assert!(on_state(&equals, Some(&published), None).passed);
}

#[test]
fn event_assertions_count_matching_scene_events() {
    let event = |kind: &str, object: &str| SceneEvent {
        tick: 3,
        scene: "scenes/room.json".into(),
        kind: kind.into(),
        label: kind.into(),
        object: Some(object.into()),
        object_uuid: None,
        position: None,
        scene_sha256: None,
    };
    let events = [event("door-opened", "door"), event("door-opened", "gate")];
    let any = expectation(json!({"event": "door-opened", "object": DOOR}));
    let assertion = any.evaluate(&Map::new(), &events, None, &names());
    assert!(assertion.passed);
    assert_eq!(assertion.id, "event-door-opened");
    assert_eq!(assertion.observed, Some(json!(1)));
    let twice = expectation(json!({"event": "door-opened", "equals": 2}));
    assert!(twice.evaluate(&Map::new(), &events, None, &names()).passed);
    let none = expectation(json!({"event": "goal-reached"}));
    assert!(!none.evaluate(&Map::new(), &events, None, &names()).passed);
    let unknown = expectation(json!({"event": "door-opened", "object": EXIT}));
    assert!(
        !unknown
            .evaluate(&Map::new(), &events, None, &names())
            .passed
    );
}

#[test]
fn routes_are_checked_against_the_declaration_and_input_actions() {
    let route = route(
        r#"{"scene": "01900000-0000-7000-8000-0000000000e1",
            "steps": [{"ticks": 10, "actions": ["move-forward", "fly"],
                       "expect": [{"state": "door.open", "equals": 1}]}],
            "expect": [{"state": "player.speed", "at_least": 1},
                       {"state": "door.open", "at_least": 1},
                       {"state": "player.position", "near": [1, 2], "within": 0.1},
                       {"state": "doors-opened", "at_least": 1}]}"#,
    );
    assert_eq!(route.ticks(), 10);
    let problems = route.check(&declaration(), |action| action == "move-forward");
    let joined: Vec<_> = problems.iter().map(ToString::to_string).collect();
    let joined = joined.join("\n");
    assert_eq!(problems.len(), 5, "{joined}");
    assert!(joined.contains("/steps/0/actions/1: \"fly\" is not an input action"));
    assert!(joined.contains("/steps/0/expect/0: equals 1 does not fit door.open"));
    assert!(joined.contains("/expect/0: \"player.speed\""));
    assert!(joined.contains("\"player.speed\" is not a state key this game declares; it declares door.open, doors-opened, player.position"));
    assert!(joined.contains("at_least and at_most need a number, but door.open"));
    assert!(joined.contains("near [1,2] must be a number or numbers in the shape"));
}

#[test]
fn route_shapes_are_rejected_before_the_game_runs() {
    for (text, expected) in [
        (r#"{"steps": []}"#, "no steps"),
        (
            r#"{"steps": [{"ticks": 0}], "expect": [{"event": "x"}]}"#,
            "/steps/0/ticks: needs at least one tick",
        ),
        (
            r#"{"steps": [{"ticks": 36001}], "expect": [{"event": "x"}]}"#,
            "limit is 36000",
        ),
        (r#"{"steps": [{"ticks": 1}]}"#, "expects nothing"),
        (
            r#"{"steps": [{"ticks": 1}], "expect": [{"state": "a", "equals": 1, "at_least": 0}]}"#,
            "/expect/0: a state test takes one of",
        ),
        (
            r#"{"steps": [{"ticks": 1}], "expect": [{"state": "a", "near": 1}]}"#,
            "non-negative within",
        ),
        (
            r#"{"steps": [{"ticks": 1}], "expect": [{"state": "a", "event": "b", "equals": 1}]}"#,
            "name one state key or one event kind",
        ),
        (
            r#"{"steps": [{"ticks": 1}], "expect": [{"event": "b", "equals": "x"}]}"#,
            "an event test counts events",
        ),
        (
            r#"{"steps": [{"ticks": 1, "jump": true}]}"#,
            "unknown field",
        ),
    ] {
        let error = ScriptedRoute::parse(text).unwrap_err();
        assert!(error.contains(expected), "{expected:?} in {error:?}");
    }
}

#[test]
fn transitions_name_the_first_difference() {
    let expected = vec![ExpectedTransition {
        from: uuid(SCENE_A),
        exit: uuid(EXIT),
        to: uuid(SCENE_B),
        arrival: uuid(START),
    }];
    let observed = |arrival: &str| SceneTransition {
        tick: 9,
        from: "scenes/a.json".into(),
        exit: "exit".into(),
        to: "scenes/b.json".into(),
        arrival: arrival.into(),
    };
    assert!(transition_assertion(&expected, &[observed("start")], &names()).passed);
    let wrong = transition_assertion(&expected, &[observed("elsewhere")], &names());
    assert!(!wrong.passed);
    assert_eq!(wrong.object.as_deref(), Some("exit"));
    assert!(wrong.detail.contains("elsewhere"), "{}", wrong.detail);
    let missing = transition_assertion(&expected, &[], &names());
    assert!(missing.detail.contains("Observed no transition"));
}

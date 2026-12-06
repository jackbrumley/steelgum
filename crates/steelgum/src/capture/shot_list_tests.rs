use super::*;
use crate::object_properties::PropertyDefinition;
use steelgum_platform::error_chain::ErrorChain;

fn interface() -> CaptureInterface {
    CaptureInterface {
        offscreen: true,
        shot_fields: vec![PropertyDefinition::choice(
            "view",
            "View",
            &["first_person", "third_person"],
        )],
        orbit_targets: vec!["feet".into()],
        motions: vec!["walk".into()],
        rigs: Vec::new(),
    }
}

fn parse(shots: &str) -> Result<ShotList, String> {
    ShotList::parse(
        &format!(
            r#"{{"kind": "steelgum.capture-shot-list", "version": 2, "offscreen": true, "shots": {shots}}}"#
        ),
        &interface(),
    )
    .map_err(|error| ErrorChain(&error).to_string())
}

#[test]
fn a_script_starts_after_the_warm_up_and_saves_each_named_step() {
    let list = parse(
        r#"[{"name": "end", "position": [0, 0], "wait_frames": 5, "input": [
            {"actions": ["move-forward"], "frames": 10, "shot": "walked"},
            {"frames": 4, "turn_degrees": [90, 0]}]}]"#,
    )
    .unwrap();
    assert!(list.offscreen);
    let shot = &list.shots[0];
    assert!(shot.step_at(WARM_UP_FRAMES - 1, true).is_none());
    assert_eq!(shot.step_at(WARM_UP_FRAMES, true).unwrap().0, 0);
    assert_eq!(shot.step_at(WARM_UP_FRAMES + 10, true).unwrap().0, 1);
    assert!(shot.step_at(WARM_UP_FRAMES + 14, true).is_none());
    let ending = shot.step_ending(WARM_UP_FRAMES + 10, true).unwrap();
    assert_eq!(ending.shot.as_deref(), Some("walked"));
    assert_eq!(shot.length(true), WARM_UP_FRAMES + 14 + 5);
    // A later shot's script starts at once.
    assert_eq!(shot.length(false), 19);
    assert_eq!(list.screenshots().collect::<Vec<_>>(), ["walked", "end"]);
    assert!(shot.placing(WARM_UP_FRAMES - 1, true));
    assert!(!shot.placing(WARM_UP_FRAMES, true));
}

#[test]
fn the_view_turns_evenly_through_each_step() {
    let list = parse(
        r#"[{"name": "a", "position": [0, 0], "yaw_degrees": 10, "pitch_degrees": 80, "input": [
            {"frames": 4, "turn_degrees": [40, 20]}, {"frames": 2}]}]"#,
    )
    .unwrap();
    let shot = &list.shots[0];
    assert_eq!(shot.view_at(0, false), [20., 85.]);
    assert_eq!(shot.view_at(3, false), [50., 88.]);
    assert_eq!(shot.view_at(5, false), [50., 88.]);
    assert_eq!(shot.view_at(WARM_UP_FRAMES - 1, true), [10., 80.]);
}

#[test]
fn frame_times_skip_the_warm_up() {
    let list = parse(
        r#"[{"name": "a", "position": [0, 0], "wait_frames": 30},
            {"name": "b", "position": [0, 0], "input": [{"frames": 3}]}]"#,
    )
    .unwrap();
    assert_eq!(list.shots[0].measured_from(true), WARM_UP_FRAMES - 30);
    assert_eq!(list.shots[0].measured_from(false), 0);
    assert_eq!(list.shots[1].measured_from(true), WARM_UP_FRAMES);
}

#[test]
fn the_game_gets_every_field_steelgum_does_not_time() {
    let list = parse(
        r#"[{"name": "feet", "position": [0, 0], "aim": true, "view": "third_person",
             "pose": {"motion": "walk", "phase": 0.25},
             "orbit": {"yaw_degrees": 60, "distance": 1.1, "target": "feet"}}]"#,
    )
    .unwrap();
    let shot = &list.shots[0];
    assert_eq!(shot.field("view").unwrap(), "third_person");
    assert_eq!(shot.field("aim").unwrap(), true);
    assert!(shot.field("pose").is_some() && shot.field("orbit").is_some());
    assert!(shot.field("position").is_none());
    assert_eq!(shot.rig, None);
}

#[test]
fn the_rig_is_read_as_its_own_field() {
    let mut interface = interface();
    interface.rigs = vec!["overview".into()];
    let list = ShotList::parse(
        r#"{"kind": "steelgum.capture-shot-list", "version": 2, "offscreen": true,
            "shots": [{"name": "a", "position": [0, 0], "rig": "overview"}]}"#,
        &interface,
    )
    .unwrap();
    assert_eq!(list.shots[0].rig.as_deref(), Some("overview"));
    assert!(list.shots[0].field("rig").is_none());
}

#[test]
fn the_stance_is_read_as_its_own_field() {
    let list = parse(
        r#"[{"name": "low", "position": [0, 0], "stance": "crouch"},
            {"name": "up", "position": [0, 0]}]"#,
    )
    .unwrap();
    assert_eq!(list.shots[0].stance.as_deref(), Some("crouch"));
    assert!(list.shots[0].field("stance").is_none());
    assert_eq!(list.shots[1].stance, None);
}

#[test]
fn rejects_bad_shots_by_name() {
    for (shots, expected) in [
        (
            r#"[{"name": "a", "position": [0, 0], "input": [{"frames": 1, "shot": "a"}]}]"#,
            "used twice",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "input": [{"frames": 0}]}]"#,
            "at least one frame",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "pitch_degrees": 89}]"#,
            "pitch within",
        ),
        (r#"[{"name": "A", "position": [0, 0]}]"#, "lowercase"),
        (
            r#"[{"name": "a", "position": [0, 0], "lens": 2}]"#,
            "unknown field \"lens\"",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "view": "top"}]"#,
            "view is \"top\"",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "orbit": {"yaw_degrees": 0, "distance": 40}}]"#,
            "orbit.distance",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "orbit": {"yaw_degrees": 0, "distance": 1, "target": "elbow"}}]"#,
            "is not one of this game's targets: feet",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "stance": ""}]"#,
            "stance must name a stance",
        ),
        (
            r#"[{"name": "a", "position": [0, 0], "stance": true}]"#,
            "/shots/0/stance: expected string",
        ),
        (r#"[]"#, "no shots"),
    ] {
        let error = parse(shots).unwrap_err();
        assert!(error.contains(expected), "{expected:?} in {error:?}");
    }
}

#[test]
fn a_list_from_another_build_is_refused() {
    let interface = interface();
    let read = |text: &str| {
        ShotList::parse(text, &interface).map_err(|error| ErrorChain(&error).to_string())
    };
    let shots = r#""shots": [{"name": "a", "position": [0, 0]}]"#;
    for text in [
        format!(r#"{{"version": 3, "offscreen": true, {shots}}}"#),
        format!(
            r#"{{"kind": "steelgum.capture-shot-list", "version": 3, "offscreen": true, {shots}}}"#
        ),
    ] {
        let error = read(&text).unwrap_err();
        assert!(error.contains("ebuild both programs"), "{error}");
    }
}

#[test]
fn the_door_game_crouch_shots_are_a_current_shot_list() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/door-game/shots/crouch.json");
    let text = std::fs::read_to_string(&path).expect("the door game's shot list");
    let interface = CaptureInterface {
        offscreen: true,
        shot_fields: Vec::new(),
        orbit_targets: Vec::new(),
        motions: Vec::new(),
        rigs: vec!["first_person".into(), "inspect".into()],
    };
    let list =
        ShotList::parse(&text, &interface).unwrap_or_else(|error| panic!("{}", ErrorChain(&error)));
    let stances: Vec<Option<&str>> = (list.shots.iter())
        .map(|shot| shot.stance.as_deref())
        .collect();
    assert_eq!(stances, [None, Some("crouch"), Some("crouch")]);
}

#[test]
fn focus_asks_for_a_report_and_names_distinct_object_ids() {
    let list = parse(
        r#"[{"name": "a", "position": [0, 0], "focus": ["door", "wall-2"]},
                        {"name": "b", "position": [0, 0], "visibility": true},
                        {"name": "c", "position": [0, 0]}]"#,
    )
    .unwrap();
    let reports: Vec<_> = list.shots.iter().map(Shot::reports_visibility).collect();
    assert_eq!(reports, [true, true, false]);
    assert_eq!(list.shots[0].focus, ["door", "wall-2"]);
    assert!(list.shots[0].fields.is_empty());
    for focus in [r#"["door", "door"]"#, r#"["Not An ID"]"#, r#"[""]"#] {
        let error = parse(&format!(
            r#"[{{"name": "a", "position": [0, 0], "focus": {focus}}}]"#
        ))
        .unwrap_err();
        assert!(error.contains("focus must list"), "{error}");
    }
}

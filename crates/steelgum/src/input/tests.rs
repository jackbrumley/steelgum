use std::collections::HashSet;
use std::path::Path;

use super::*;
use crate::project::test_manifest::{derived, upgrade};
use crate::project::{ProjectError, ProjectManifest, save_input_bindings};
use steelgum_platform::error_chain::ErrorChain;

const INPUT: &str = r#"{
  "contexts": [
    {"id": "gameplay", "label": "Gameplay"},
    {"id": "on-foot", "label": "On foot", "parent": "gameplay"},
    {"id": "seated", "label": "In a vehicle", "parent": "gameplay"},
    {"id": "menu", "label": "Menus"}
  ],
  "actions": [
    {"id": "fire", "label": "Fire", "context": "gameplay", "bindings": ["MouseLeft"]},
    {"id": "jump", "label": "Jump", "context": "on-foot", "bindings": ["Space"]},
    {"id": "crouch", "label": "Crouch", "context": "on-foot", "bindings": ["KeyC"]},
    {"id": "sprint", "label": "Sprint", "context": "on-foot", "bindings": ["ShiftLeft", "ShiftRight"]},
    {"id": "move-left", "label": "Move left", "context": "on-foot", "bindings": ["KeyA"]},
    {"id": "move-right", "label": "Move right", "context": "on-foot", "bindings": ["KeyD"]},
    {"id": "observe", "label": "Observe", "context": "seated", "bindings": ["KeyC"]},
    {"id": "menu-next", "label": "Next item", "context": "menu", "bindings": ["ArrowDown", "Tab"]},
    {"id": "menu-previous", "label": "Previous item", "context": "menu", "bindings": ["ArrowUp", "Shift+Tab"]}
  ]
}"#;

/// An `input` section written with labels, with the UUIDs the format
/// migration gives its records and references.
fn upgraded(labels: &str) -> String {
    let manifest =
        format!(r#"{{"version":1,"name":"Game","scene":"scenes/room.json","input":{labels}}}"#);
    let manifest: serde_json::Value =
        serde_json::from_str(&upgrade(&manifest)).expect("an upgraded manifest");
    manifest["input"].to_string()
}

fn context_uuid(label: &str) -> crate::identity::Uuid {
    derived("input_context", None, label)
}

pub(super) fn action_uuid(label: &str) -> crate::identity::Uuid {
    derived("input_action", None, label)
}

pub(super) fn project() -> crate::identity::Uuid {
    crate::identity::Uuid::parse(crate::kinds::history::FIXTURE_PROJECT).expect("a UUID")
}

pub(super) fn config() -> InputConfig {
    serde_json::from_str(&upgraded(INPUT)).expect("valid input JSON")
}

pub(super) fn map() -> InputMap {
    InputMap::new(config()).expect("valid input map")
}

fn binding(text: &str) -> Binding {
    text.parse().expect("valid binding")
}

#[derive(Default)]
pub(super) struct Keys {
    held: HashSet<Input>,
    pressed_now: HashSet<Input>,
}

impl Keys {
    pub(super) fn press(&mut self, name: &str) {
        let input = Input::from_name(name).expect("known input");
        self.held.insert(input);
        self.pressed_now.insert(input);
    }

    pub(super) fn release(&mut self, name: &str) {
        self.held
            .remove(&Input::from_name(name).expect("known input"));
    }

    pub(super) fn next_frame(&mut self) {
        self.pressed_now.clear();
    }
}

impl InputSource for Keys {
    fn pressed(&self, input: Input) -> bool {
        self.held.contains(&input)
    }

    fn just_pressed(&self, input: Input) -> bool {
        self.pressed_now.contains(&input)
    }
}

#[test]
fn bindings_read_as_players_see_them_in_prompts() {
    let label = |text: &str| binding(text).player_label();
    assert_eq!(label("KeyF"), "F");
    assert_eq!(label("Digit4"), "4");
    assert_eq!(label("Shift+KeyE"), "Shift+E");
    assert_eq!(label("Space"), "Space");
    assert_eq!(label("MouseLeft"), "MouseLeft");
}

#[test]
fn bindings_round_trip_in_canonical_order() {
    assert_eq!(binding("Shift+Ctrl+KeyS").to_string(), "Ctrl+Shift+KeyS");
    assert_eq!(
        binding("MouseRight").input,
        Input::Mouse(MouseButton::Right)
    );
    assert_eq!(binding("Super+F5").modifiers, Modifiers::SUPER);
    assert_eq!(binding("WheelDown").input, Input::Wheel(Wheel::Down));
    assert_eq!(binding("Shift+WheelUp").to_string(), "Shift+WheelUp");
    for name in KEY_NAMES {
        assert_eq!(binding(name).to_string(), *name);
    }
}

#[test]
fn rejects_unreadable_bindings_with_the_text() {
    for (text, reason) in [
        ("KeyWW", "unknown input"),
        ("", "unknown input"),
        ("Hyper+KeyA", "unknown modifier"),
        ("Shift+Shift+KeyA", "repeats a modifier"),
        ("Ctrl+ShiftLeft", "modifier key"),
    ] {
        let error = text.parse::<Binding>().expect_err(text);
        assert_eq!(error.text, text);
        assert!(error.reason.contains(reason), "{text}: {}", error.reason);
    }
}

#[test]
fn reports_invalid_declarations_with_their_ids() {
    let input = upgraded(INPUT);
    let reference = |field: &str, label: &str| format!(r#""{field}":"{}""#, context_uuid(label));
    let references = [
        (
            reference("context", "seated"),
            reference("context", "boat"),
            format!("names undeclared context {}", context_uuid("boat")),
        ),
        (
            reference("parent", "gameplay"),
            reference("parent", "menu"),
            format!(
                "parent {}, which is not declared before it",
                context_uuid("menu")
            ),
        ),
    ];
    for (from, to, expected) in references {
        let text = input.replacen(&from, &to, 1);
        let config: InputConfig = serde_json::from_str(&text).expect("well-formed JSON");
        let error = config.validate().expect_err(&expected).to_string();
        assert!(error.contains(&expected), "{error}");
    }
    let cases = [
        (
            r#""bindings": ["Space"]"#,
            r#""bindings": ["Space", "Space"]"#,
            "lists binding Space twice",
        ),
        (
            r#""id": "crouch""#,
            r#""id": "jump""#,
            r#""jump" is declared twice"#,
        ),
        (
            r#""bindings": ["KeyC"]}"#,
            r#""bindings": ["KeyA"]}"#,
            r#"triggers both "crouch" and "move-left""#,
        ),
        (
            r#""label": "Fire""#,
            r#""label": " ""#,
            r#"input action "fire" needs"#,
        ),
    ];
    for (from, to, expected) in cases {
        let text = upgraded(&INPUT.replacen(from, to, 1));
        let config: InputConfig = serde_json::from_str(&text).expect("well-formed JSON");
        let error = config.validate().expect_err(expected).to_string();
        assert!(error.contains(expected), "{error}");
    }
    let unknown_key = input.replacen("\"KeyD\"", "\"KeyDD\"", 1);
    let error = serde_json::from_str::<InputConfig>(&unknown_key).expect_err("unknown key");
    assert!(error.to_string().contains("KeyDD"), "{error}");
}

#[test]
fn shared_keys_are_allowed_in_contexts_that_are_never_live_together() {
    let map = map();
    let crouch = map.action_by_label("crouch").expect("crouch");
    let observe = map.action_by_label("observe").expect("observe");
    let on_foot = map.context("on-foot").expect("on foot");
    let seated = map.context("seated").expect("seated");
    let fire = map.action_by_label("fire").expect("fire");
    assert!(map.is_live(crouch, on_foot) && !map.is_live(crouch, seated));
    assert!(map.is_live(observe, seated) && !map.is_live(observe, on_foot));
    assert!(map.is_live(fire, on_foot) && map.is_live(fire, seated));
}

#[test]
fn manifest_reports_input_errors_with_the_file() {
    let manifest = |input: &str| {
        format!(
            r#"{{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Game","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","runner":null,"assets":null,"input":{input}}}"#
        )
    };
    let input = upgraded(INPUT);
    let parsed = ProjectManifest::parse(Path::new("steelgum.json"), manifest(&input).as_bytes())
        .expect("valid manifest");
    assert_eq!(parsed.input, Some(config()));
    let conflicting = input.replacen("\"MouseLeft\"", "\"Space\"", 1);
    let error = ProjectManifest::parse(
        Path::new("steelgum.json"),
        manifest(&conflicting).as_bytes(),
    )
    .expect_err("conflict");
    assert!(matches!(error, ProjectError::Input { .. }));
    assert_eq!(
        ErrorChain(&error).to_string(),
        r#"invalid input actions in steelgum.json: binding Space triggers both "fire" and "jump", whose contexts can be live together"#
    );
}

#[test]
fn actions_follow_their_bindings_and_the_live_context() {
    let map = map();
    let jump = map.action_by_label("jump").expect("jump");
    let fire = map.action_by_label("fire").expect("fire");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    let mut keys = Keys::default();

    keys.press("Space");
    keys.press("MouseLeft");
    state.update(&map, &keys);
    assert!(state.pressed(jump) && state.just_pressed(jump) && state.pressed(fire));

    keys.next_frame();
    state.update(&map, &keys);
    assert!(state.pressed(jump) && !state.just_pressed(jump));

    state.set_context(map.context("seated").expect("context"));
    state.update(&map, &keys);
    assert!(!state.pressed(jump) && state.just_released(jump));
    assert!(state.pressed(fire), "a parent context's action stays live");

    state.release_all();
    assert!(!state.pressed(fire) && state.just_released(fire));
}

#[test]
fn a_tap_within_one_frame_still_counts() {
    let map = map();
    let crouch = map.action_by_label("crouch").expect("crouch");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    let mut keys = Keys::default();
    keys.press("KeyC");
    keys.release("KeyC");
    state.update(&map, &keys);
    assert!(state.just_pressed(crouch) && !state.pressed(crouch));
}

#[test]
fn each_wheel_step_triggers_its_action_once() {
    let config: InputConfig = serde_json::from_str(&upgraded(
        r#"{"contexts":[{"id":"play","label":"Play"}],
            "actions":[
              {"id":"next","label":"Next","context":"play","bindings":["WheelDown"]},
              {"id":"zoom","label":"Zoom","context":"play","bindings":["Ctrl+WheelUp"]}]}"#,
    ))
    .expect("valid input JSON");
    let map = InputMap::new(config).expect("valid input map");
    let next = map.action_by_label("next").expect("next");
    let zoom = map.action_by_label("zoom").expect("zoom");
    let mut state = ActionState::new(&map, map.context("play").expect("context"));
    let mut keys = Keys::default();
    let wheel = |keys: &mut Keys, name: &str| {
        keys.pressed_now
            .insert(Input::from_name(name).expect("known input"));
    };

    // A step is a press and release within one frame, so steps on
    // consecutive frames each trigger the action.
    for _ in 0..2 {
        wheel(&mut keys, "WheelDown");
        state.update(&map, &keys);
        assert!(state.just_pressed(next) && !state.pressed(next));
        keys.next_frame();
    }
    state.update(&map, &keys);
    assert!(!state.just_pressed(next) && !state.just_released(next));

    wheel(&mut keys, "WheelUp");
    state.update(&map, &keys);
    assert!(!state.just_pressed(zoom), "the chord needs Ctrl held");
    keys.next_frame();
    keys.press("ControlLeft");
    wheel(&mut keys, "WheelUp");
    state.update(&map, &keys);
    assert!(state.just_pressed(zoom));
}

#[test]
fn a_chord_takes_precedence_over_its_plain_key() {
    let map = map();
    let next = map.action_by_label("menu-next").expect("next");
    let previous = map.action_by_label("menu-previous").expect("previous");
    let mut state = ActionState::new(&map, map.context("menu").expect("context"));
    let mut keys = Keys::default();

    keys.press("ShiftRight");
    keys.press("Tab");
    state.update(&map, &keys);
    assert!(state.just_pressed(previous) && !state.pressed(next));

    keys.next_frame();
    keys.release("ShiftRight");
    state.update(&map, &keys);
    assert!(state.just_released(previous));
    assert!(state.pressed(next) && !state.just_pressed(next));
}

#[test]
fn a_held_input_does_not_trigger_an_action_that_becomes_live() {
    let mut config = config();
    config.actions[0].bindings = vec![binding("Escape")];
    config.actions[7].bindings = vec![binding("Escape")];
    let map = InputMap::new(config).expect("valid map");
    let fire = map.action_by_label("fire").expect("fire");
    let next = map.action_by_label("menu-next").expect("next");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    let mut keys = Keys::default();
    keys.press("Escape");
    state.update(&map, &keys);
    assert!(state.just_pressed(fire));

    state.set_context(map.context("menu").expect("context"));
    keys.next_frame();
    state.update(&map, &keys);
    assert!(state.pressed(next) && !state.just_pressed(next));
}

#[test]
fn modifiers_do_not_block_plain_bindings_without_a_chord() {
    let map = map();
    let sprint = map.action_by_label("sprint").expect("sprint");
    let right = map.action_by_label("move-right").expect("right");
    let left = map.action_by_label("move-left").expect("left");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    let mut keys = Keys::default();
    keys.press("ShiftLeft");
    keys.press("KeyD");
    state.update(&map, &keys);
    assert!(state.pressed(sprint) && state.pressed(right));
    assert_eq!(state.axis(left, right), 1.0);
}

#[test]
fn rebinding_rejects_conflicts_and_keeps_the_map() {
    let mut map = map();
    let jump = map.action_by_label("jump").expect("jump");
    let error = map
        .rebind(jump, vec![binding("KeyC")])
        .expect_err("conflict");
    assert_eq!(
        error,
        InputMapError::Conflict {
            binding: binding("KeyC"),
            first: "crouch".into(),
            second: "jump".into(),
        }
    );
    assert_eq!(map.bindings(jump), [binding("Space")]);
    map.rebind(jump, vec![binding("KeyJ"), binding("Ctrl+Space")])
        .expect("free bindings");
    assert!(!map.is_default(jump));
    map.reset(jump);
    assert!(map.is_default(jump));
}

#[test]
fn player_bindings_swap_keys_and_report_what_they_skip() {
    let mut map = map();
    let mut player = PlayerBindings::default();
    let saved = [
        ("jump", vec!["KeyC"]),
        ("crouch", vec!["Space"]),
        ("fire", vec!["KeyA"]),
        ("dance", vec!["KeyK"]),
        ("move-left", vec!["Shift+Nope"]),
    ];
    for (action, bindings) in saved {
        player.actions.insert(
            action_uuid(action),
            PlayerAction {
                bindings: bindings.into_iter().map(Into::into).collect(),
                mode: BindingMode::Hold,
            },
        );
    }
    let issues = map.apply_player_bindings(&player);
    assert_eq!(
        map.bindings(map.action_by_label("jump").unwrap()),
        [binding("KeyC")]
    );
    assert_eq!(
        map.bindings(map.action_by_label("crouch").unwrap()),
        [binding("Space")]
    );
    assert!(map.is_default(map.action_by_label("fire").unwrap()));
    assert!(map.is_default(map.action_by_label("move-left").unwrap()));
    let issues: Vec<_> = issues.iter().map(ToString::to_string).collect();
    assert_eq!(issues.len(), 3, "{issues:?}");
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains(&format!("unknown action {}", action_uuid("dance"))))
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("\"move-left\"") && issue.contains("Shift+Nope"))
    );
    assert!(
        issues
            .iter()
            .any(|issue| issue.contains("\"fire\"") && issue.contains("KeyA"))
    );

    let changed = map.player_bindings();
    let mut expected = vec![action_uuid("crouch"), action_uuid("jump")];
    expected.sort();
    assert_eq!(
        changed.actions.keys().copied().collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn player_bindings_save_and_load_outside_the_project() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("settings/input-bindings.json");
    assert!(
        PlayerBindings::load(&path, project())
            .expect("missing is fine")
            .is_none()
    );
    let mut map = map();
    map.rebind(map.action_by_label("jump").unwrap(), Vec::new())
        .expect("unbind");
    let player = map.player_bindings();
    player.save(&path).expect("save");
    let loaded = PlayerBindings::load(&path, project())
        .expect("load")
        .expect("saved");
    assert_eq!(loaded.document, player);
    assert!(loaded.notice.is_none());
    assert_eq!(
        loaded.document.actions[&action_uuid("jump")],
        PlayerAction {
            bindings: Vec::new(),
            mode: BindingMode::Hold
        }
    );

    let newer = r#"{"kind":"steelgum.player-bindings","version":3,"actions":{}}"#;
    std::fs::write(&path, newer).expect("write");
    let error = PlayerBindings::load(&path, project()).expect_err("future version");
    let message = ErrorChain(&error).to_string();
    assert!(message.contains("newer"), "{message}");
    assert_eq!(std::fs::read_to_string(&path).expect("read"), newer);
}

#[test]
fn version_one_player_bindings_are_upgraded_and_written_back() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("input-bindings.json");
    std::fs::write(&path, r#"{"version":1,"actions":{"jump":["KeyJ"]}}"#).expect("write");
    let loaded = PlayerBindings::load(&path, project())
        .expect("load")
        .expect("saved");
    assert_eq!(
        loaded.document.actions[&action_uuid("jump")],
        PlayerAction {
            bindings: vec!["KeyJ".to_owned()],
            mode: BindingMode::Hold
        }
    );
    assert!(
        loaded
            .notice
            .is_some_and(|notice| notice.contains("version 1 to version 2"))
    );
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("read")).expect("json");
    assert_eq!(saved["kind"], "steelgum.player-bindings");
    assert_eq!(saved["version"], 2);
    let again = PlayerBindings::load(&path, project())
        .expect("load")
        .expect("saved");
    assert!(again.notice.is_none());
}

#[test]
fn a_game_keeps_its_player_bindings_in_its_own_config_folder() {
    let path = PlayerBindings::path_for_game("groundsector").expect("a valid game ID");
    assert!(path.ends_with("groundsector/input.json"), "{path:?}");
    assert!(path.is_absolute(), "{path:?}");
    for game in ["", "Ground Sector", "../escape", "steelgum"] {
        assert!(
            PlayerBindings::path_for_game(game).is_err(),
            "{game:?} was accepted"
        );
    }
}

#[test]
fn editing_default_bindings_checks_revision_and_conflicts() {
    let folder = tempfile::tempdir().expect("temporary folder");
    let input = upgraded(INPUT);
    let manifest = format!(
        r#"{{"kind": "steelgum.project", "version": 2, "uuid": "01900000-0000-7000-8000-000000000000", "name": "Game", "scene": "2b07fb6b-87fe-5113-a764-17fb82174732", "runner": null, "assets": null, "input": {input}}}"#
    );
    std::fs::write(folder.path().join("steelgum.json"), manifest).expect("write");
    let root = folder.path();

    let stale = save_input_bindings(root, "jump", &[binding("KeyJ")], &[binding("KeyK")]);
    assert!(matches!(stale, Err(ProjectError::Stale)));
    let conflict = save_input_bindings(root, "jump", &[binding("Space")], &[binding("KeyC")]);
    assert!(matches!(conflict, Err(ProjectError::Input { .. })));
    let unknown = save_input_bindings(root, "dance", &[], &[binding("KeyK")]);
    assert!(
        ErrorChain(&unknown.expect_err("unknown"))
            .to_string()
            .contains("\"dance\"")
    );

    let receipt =
        save_input_bindings(root, "jump", &[binding("Space")], &[binding("KeyJ")]).expect("saved");
    let saved = ProjectManifest::discover(root)
        .expect("valid")
        .expect("manifest");
    let input = saved.input.expect("input");
    let jump = input
        .actions
        .iter()
        .find(|action| action.id == "jump")
        .expect("jump");
    assert_eq!(jump.bindings, [binding("KeyJ")]);
    assert!(receipt.after.contains("\"KeyJ\"") && receipt.before.contains("\"Space\""));
}

#[test]
fn analog_holds_give_fractional_values_and_axes() {
    let map = map();
    let left = map.action_by_label("move-left").expect("left");
    let right = map.action_by_label("move-right").expect("right");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    let keys = Keys::default();
    state.hold(right, 0.5).expect("in range");
    state.update(&map, &keys);
    assert!(state.pressed(right) && state.just_pressed(right));
    assert_eq!(state.value(right), 0.5);
    assert_eq!(state.axis(left, right), 0.5);
    state.hold(left, 0.25).expect("in range");
    state.update(&map, &keys);
    assert!(!state.just_pressed(right), "a kept hold presses once");
    assert_eq!(state.axis(left, right), 0.25);
    state.end_holds();
    state.update(&map, &keys);
    assert!(state.just_released(right) && !state.pressed(left));
    assert_eq!(state.axis(left, right), 0.);
}

#[test]
fn a_held_binding_gives_the_full_value_over_a_hold() {
    let map = map();
    let right = map.action_by_label("move-right").expect("right");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    let mut keys = Keys::default();
    keys.press("KeyD");
    state.hold(right, 0.3).expect("in range");
    state.update(&map, &keys);
    assert_eq!(state.value(right), 1.);
}

#[test]
fn holds_outside_zero_to_one_are_refused() {
    let map = map();
    let right = map.action_by_label("move-right").expect("right");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    for strength in [-0.1, 1.5, f32::NAN] {
        assert!(state.hold(right, strength).is_err(), "{strength}");
    }
    state.update(&map, &Keys::default());
    assert!(!state.pressed(right));
}

#[test]
fn holds_outside_the_live_context_do_not_press() {
    let map = map();
    let observe = map.action_by_label("observe").expect("observe");
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    state.hold(observe, 1.).expect("in range");
    state.update(&map, &Keys::default());
    assert!(!state.pressed(observe));
    assert_eq!(state.value(observe), 0.);
}

#[test]
fn look_turns_last_one_update() {
    let map = map();
    let mut state = ActionState::new(&map, map.context("on-foot").expect("context"));
    state.turn([10., 2.]);
    state.turn([5., -1.]);
    state.update(&map, &Keys::default());
    assert_eq!(state.look_degrees(), [15., 1.]);
    state.update(&map, &Keys::default());
    assert_eq!(state.look_degrees(), [0., 0.]);
}

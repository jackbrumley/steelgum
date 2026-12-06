//! Toggled actions: what switches them on and off, and how the player's
//! bindings file stores the choice.

use super::tests::{Keys, action_uuid, map, project};
use super::*;

fn toggled(name: &str) -> (InputMap, ActionId, ActionState) {
    let mut map = map();
    let action = map.action_by_label(name).expect("declared action");
    map.set_binding_mode(action, BindingMode::Toggle);
    let state = ActionState::new(&map, map.context("on-foot").expect("context"));
    (map, action, state)
}

#[test]
fn a_press_switches_a_toggled_action_on_until_the_next_press() {
    let (map, sprint, mut state) = toggled("sprint");
    let mut keys = Keys::default();
    keys.press("ShiftLeft");
    state.update(&map, &keys);
    assert!(state.pressed(sprint) && state.just_pressed(sprint));
    assert_eq!(state.value(sprint), 1.);

    keys.release("ShiftLeft");
    keys.next_frame();
    for _ in 0..3 {
        state.update(&map, &keys);
        assert!(state.pressed(sprint), "released key keeps a toggle on");
        assert!(!state.just_pressed(sprint));
    }

    // The other binding switches it off; holding it does not switch it back.
    keys.press("ShiftRight");
    state.update(&map, &keys);
    assert!(!state.pressed(sprint) && state.just_released(sprint));
    assert!(!state.just_pressed(sprint));
    keys.next_frame();
    state.update(&map, &keys);
    assert!(!state.pressed(sprint) && !state.just_released(sprint));
}

#[test]
fn a_starting_analog_hold_switches_a_toggle_like_a_press() {
    let (map, sprint, mut state) = toggled("sprint");
    let keys = Keys::default();
    state.hold(sprint, 0.4).expect("valid strength");
    state.update(&map, &keys);
    assert_eq!(state.value(sprint), 1.);
    state.hold(sprint, 0.).expect("valid strength");
    state.update(&map, &keys);
    assert!(state.pressed(sprint), "ending the hold keeps the toggle on");
    state.hold(sprint, 1.).expect("valid strength");
    state.update(&map, &keys);
    assert!(!state.pressed(sprint));
}

#[test]
fn leaving_the_context_focus_loss_and_a_game_release_end_a_toggle() {
    let (map, sprint, mut state) = toggled("sprint");
    let mut keys = Keys::default();
    let press = |state: &mut ActionState, keys: &mut Keys| {
        keys.press("ShiftLeft");
        state.update(&map, keys);
        keys.release("ShiftLeft");
        keys.next_frame();
        state.update(&map, keys);
        assert!(state.pressed(sprint));
    };

    press(&mut state, &mut keys);
    state.set_context(map.context("menu").expect("context"));
    state.update(&map, &keys);
    assert!(!state.pressed(sprint) && state.just_released(sprint));
    state.set_context(map.context("on-foot").expect("context"));
    state.update(&map, &keys);
    assert!(
        !state.pressed(sprint),
        "returning does not switch it back on"
    );

    press(&mut state, &mut keys);
    state.release_all();
    state.update(&map, &keys);
    assert!(!state.pressed(sprint));

    press(&mut state, &mut keys);
    state.end_toggles();
    state.update(&map, &keys);
    assert!(!state.pressed(sprint) && state.just_released(sprint));
}

#[test]
fn end_toggles_leaves_held_actions_alone() {
    let (map, sprint, mut state) = toggled("sprint");
    let jump = map.action_by_label("jump").expect("declared");
    let mut keys = Keys::default();
    keys.press("Space");
    state.update(&map, &keys);
    state.end_toggles();
    state.update(&map, &keys);
    assert!(state.pressed(jump));
    assert!(!state.pressed(sprint));
}

#[test]
fn the_player_bindings_file_keeps_each_actions_mode() {
    let (mut map, sprint, _) = toggled("sprint");
    assert!(
        !map.is_default(sprint),
        "a toggle is a change from the defaults"
    );
    let saved = map.player_bindings();
    assert_eq!(
        saved.actions[&action_uuid("sprint")],
        PlayerAction {
            bindings: vec!["ShiftLeft".to_owned(), "ShiftRight".to_owned()],
            mode: BindingMode::Toggle,
        }
    );
    let text = serde_json::to_string(&saved).expect("serialise");
    assert!(text.contains(r#""mode":"toggle""#), "{text}");

    map.reset(sprint);
    assert_eq!(map.binding_mode(sprint), BindingMode::Hold);
    assert!(map.is_default(sprint));
    assert!(map.apply_player_bindings(&saved).is_empty());
    assert_eq!(map.binding_mode(sprint), BindingMode::Toggle);

    let folder = tempfile::tempdir().expect("temporary folder");
    let path = folder.path().join("input.json");
    saved.save(&path).expect("save");
    let loaded = PlayerBindings::load(&path, project())
        .expect("load")
        .expect("saved");
    assert_eq!(loaded.document, saved);
}

#[test]
fn a_mode_is_required_and_spelled_hold_or_toggle() {
    let sprint = action_uuid("sprint");
    let parse = |entry: &str| {
        let text = format!(
            r#"{{"kind":"steelgum.player-bindings","version":2,"actions":{{"{sprint}":{entry}}}}}"#
        );
        PlayerBindings::parse(std::path::Path::new("input.json"), &text, project())
    };
    assert!(parse(r#"{"bindings":["KeyQ"],"mode":"toggle"}"#).is_ok());
    for entry in [
        r#"{"bindings":["KeyQ"]}"#,
        r#"{"bindings":["KeyQ"],"mode":"latch"}"#,
        r#"["KeyQ"]"#,
    ] {
        assert!(parse(entry).is_err(), "{entry} should be refused");
    }
}

#[test]
fn an_authored_toggle_is_the_default_the_player_file_can_override() {
    let mut config = super::tests::config();
    let sprint = config
        .actions
        .iter_mut()
        .find(|action| action.id == "sprint")
        .expect("declared");
    sprint.mode = BindingMode::Toggle;
    let mut map = InputMap::new(config).expect("valid");
    let sprint = map.action_by_label("sprint").expect("declared");
    assert_eq!(map.binding_mode(sprint), BindingMode::Toggle);
    assert!(map.is_default(sprint));
    assert!(map.player_bindings().actions.is_empty());

    map.set_binding_mode(sprint, BindingMode::Hold);
    let saved = map.player_bindings();
    assert_eq!(
        saved.actions[&action_uuid("sprint")].mode,
        BindingMode::Hold
    );
    map.reset(sprint);
    assert_eq!(
        map.binding_mode(sprint),
        BindingMode::Toggle,
        "reset restores the authored mode"
    );
    assert!(map.apply_player_bindings(&saved).is_empty());
    assert_eq!(map.binding_mode(sprint), BindingMode::Hold);
    assert!(
        map.apply_player_bindings(&PlayerBindings::default())
            .is_empty()
    );
    assert_eq!(map.binding_mode(sprint), BindingMode::Toggle);
}

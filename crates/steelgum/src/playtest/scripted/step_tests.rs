use schemars::JsonSchema;
use serde_json::json;

use super::super::ScriptedRoute;
use super::*;
use crate::declaration::{CommandKey, DeclarationBuilder, StateKey};

#[derive(JsonSchema)]
#[expect(dead_code, reason = "only the derived schema is used")]
struct Loadout {
    primary: String,
    magazines: u8,
}

const EQUIP: CommandKey<Loadout> = CommandKey::new("equip", "Equip a loadout.");

fn declaration() -> GameDeclaration {
    DeclarationBuilder::default()
        .state(StateKey::<bool>::new("door.open", ""))
        .command(EQUIP)
        .build()
        .unwrap()
}

fn known(action: &str) -> bool {
    ["move-forward", "move-left", "sprint"].contains(&action)
}

/// A route with one step, and an expectation so it parses.
fn one_step(step: &str) -> String {
    format!(r#"{{"steps": [{step}], "expect": [{{"state": "door.open", "equals": true}}]}}"#)
}

fn parse_error(step: &str) -> String {
    ScriptedRoute::parse(&one_step(step)).unwrap_err()
}

fn game_problems(step: &str) -> Vec<String> {
    let route = ScriptedRoute::parse(&one_step(step)).unwrap();
    route
        .check(&declaration(), known)
        .iter()
        .map(ToString::to_string)
        .collect()
}

#[test]
fn a_step_with_every_feature_parses_and_fits_the_game() {
    let step = r#"{"ticks": 4, "actions": ["sprint"],
                   "analog": {"move-forward": 0.6, "move-left": 1},
                   "turn_degrees": [90, -10],
                   "commands": [{"command": "equip",
                                 "arguments": {"primary": "rifle", "magazines": 3}}]}"#;
    let route = ScriptedRoute::parse(&one_step(step)).unwrap();
    let parsed = &route.steps[0];
    assert_eq!(parsed.analog["move-forward"], 0.6);
    assert_eq!(parsed.turn_degrees, Some([90., -10.]));
    assert_eq!(parsed.commands[0].command, "equip");
    assert!(route.check(&declaration(), known).is_empty());
}

#[test]
fn analog_strengths_must_be_above_zero_and_at_most_one() {
    for strength in ["0", "-0.5", "1.5"] {
        let error = parse_error(&format!(
            r#"{{"ticks": 1, "analog": {{"move-forward": {strength}}}}}"#
        ));
        assert!(
            error.contains("/steps/0/analog/move-forward: ") && error.contains("at most 1"),
            "{strength}: {error}"
        );
    }
    let error = parse_error(r#"{"ticks": 1, "analog": {"move-forward": "fast"}}"#);
    assert!(error.contains("invalid type"), "{error}");
}

#[test]
fn an_action_is_held_either_fully_or_at_a_strength() {
    let error = parse_error(
        r#"{"ticks": 1, "actions": ["move-forward"], "analog": {"move-forward": 0.5}}"#,
    );
    assert!(
        error.contains("/steps/0/analog/move-forward: \"move-forward\" is also in actions"),
        "{error}"
    );
}

#[test]
fn analog_actions_must_be_input_actions() {
    let problems = game_problems(r#"{"ticks": 1, "analog": {"fly": 0.5}}"#);
    assert_eq!(
        problems,
        ["/steps/0/analog/fly: \"fly\" is not an input action in the project's input section"]
    );
}

#[test]
fn turns_must_be_finite_pairs() {
    let error = parse_error(r#"{"ticks": 1, "turn_degrees": [90]}"#);
    assert!(error.contains("invalid length"), "{error}");
    let step = RouteStep {
        ticks: 1,
        actions: Vec::new(),
        analog: BTreeMap::new(),
        turn_degrees: Some([f32::INFINITY, 0.]),
        commands: Vec::new(),
        expect: Vec::new(),
    };
    let problems = step.shape_problems("/steps/2");
    assert_eq!(problems[0].pointer, "/steps/2/turn_degrees");
}

#[test]
fn a_turn_spreads_evenly_and_completes_on_the_last_tick() {
    let route =
        ScriptedRoute::parse(&one_step(r#"{"ticks": 3, "turn_degrees": [90, -30]}"#)).unwrap();
    let step = &route.steps[0];
    let shares: Vec<_> = (0..3).map(|tick| step.turn_at(tick)).collect();
    for share in &shares {
        assert!((share[0] - 30.).abs() < 1e-4, "{shares:?}");
        assert!((share[1] + 10.).abs() < 1e-4, "{shares:?}");
    }
    let total: f32 = shares.iter().map(|share| share[0]).sum();
    assert!((total - 90.).abs() < 1e-4);
    assert_eq!(step.turn_at(3), [0., 0.]);
    let still = ScriptedRoute::parse(&one_step(r#"{"ticks": 2}"#)).unwrap();
    assert_eq!(still.steps[0].turn_at(0), [0., 0.]);
}

#[test]
fn commands_need_a_stable_name_and_arguments() {
    let error =
        parse_error(r#"{"ticks": 1, "commands": [{"command": "Equip Now", "arguments": {}}]}"#);
    assert!(
        error.contains("/steps/0/commands/0/command: \"Equip Now\" must be a stable ID"),
        "{error}"
    );
    let error = parse_error(r#"{"ticks": 1, "commands": [{"command": "equip"}]}"#);
    assert!(error.contains("missing field `arguments`"), "{error}");
}

#[test]
fn commands_must_be_declared_by_the_game() {
    let problems =
        game_problems(r#"{"ticks": 1, "commands": [{"command": "reload", "arguments": null}]}"#);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with(
            "/steps/0/commands/0/command: \"reload\" is not a command this game declares; it declares equip"
        ),
        "{problems:?}"
    );
}

#[test]
fn command_arguments_are_checked_against_the_declared_schema() {
    let problems = game_problems(
        r#"{"ticks": 1, "commands": [
              {"command": "equip", "arguments": {"primary": "rifle", "magazines": 2}},
              {"command": "equip", "arguments": {"primary": 7, "magazines": 2}},
              {"command": "equip", "arguments": {"primary": "rifle"}}]}"#,
    );
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(
        problems[0].starts_with("/steps/0/commands/1/arguments/primary: "),
        "{problems:?}"
    );
    assert!(
        problems[1].starts_with("/steps/0/commands/2/arguments"),
        "{problems:?}"
    );
}

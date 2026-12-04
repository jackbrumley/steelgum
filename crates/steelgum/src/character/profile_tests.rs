use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::kinds::{KindContext, NamedFiles, engine_kind};

pub(super) const EXAMPLE: &str =
    include_str!("../../../../schemas/steelgum.character-profile/example.json");

pub(super) fn example() -> CharacterProfile {
    parse_profile(EXAMPLE, Path::new("example.json")).expect("the example profile is valid")
}

/// The JSON Pointers of every problem with the example after `edit`.
fn problems(edit: impl FnOnce(&mut Value)) -> Vec<String> {
    let mut value: Value = serde_json::from_str(EXAMPLE).expect("the example parses");
    edit(&mut value);
    let kind = engine_kind::<CharacterProfile>().expect("the kind is registered");
    let context = KindContext {
        root: Path::new("."),
        document: Path::new("profile.json"),
        named_files: NamedFiles::Skip,
    };
    match kind.load(value, &context) {
        Ok(_) => Vec::new(),
        Err(error) => error
            .problems
            .into_iter()
            .map(|problem| problem.pointer)
            .collect(),
    }
}

#[test]
fn the_example_profile_loads_with_its_stances_and_tiers() {
    let profile = example();
    assert_eq!(profile.start_stance, "stand");
    assert_eq!(profile.stances.len(), 3);
    assert_eq!(
        profile.stance("prone").map(|stance| stance.shape.height()),
        Some(0.43)
    );
    assert_eq!(profile.actions().len(), 8);
    assert!(problems(|_| {}).is_empty());
}

#[test]
fn stance_and_tier_rules_name_the_value_at_fault() {
    assert_eq!(
        problems(|value| value["stances"][1]["id"] = json!("stand")),
        ["/stances/1/id", "/controls/stances/crouch"]
    );
    assert_eq!(
        problems(|value| value["start_stance"] = json!("sit")),
        ["/start_stance", "/stances/0"]
    );
    assert_eq!(
        problems(|value| value["stances"][0]["shape"]["radius"] = json!(0.9)),
        ["/stances/0/shape/radius"]
    );
    assert_eq!(
        problems(|value| value["stances"][1]["speeds"] = json!({"sprint": 3})),
        ["/stances/1/speeds"]
    );
    assert_eq!(
        problems(|value| value["stances"][1]["speeds"]["run"] = json!(3)),
        ["/stances/1/speeds/run"]
    );
    assert_eq!(
        problems(|value| value["stances"][2]["eye_height"] = json!(0.5)),
        ["/stances/2/eye_height"]
    );
    assert_eq!(
        problems(|value| value["step_height"] = json!(0.5)),
        ["/step_height"]
    );
}

#[test]
fn controls_need_an_action_for_every_stance_and_tier_but_the_start_and_base() {
    assert_eq!(
        problems(|value| {
            value["controls"]["stances"] = json!({"crouch": "crouch"});
        }),
        ["/stances/2"]
    );
    assert_eq!(
        problems(|value| value["controls"]["tiers"]["walk"] = json!("walk")),
        ["/controls/tiers/walk"]
    );
    assert_eq!(
        problems(|value| value["controls"]["forward"] = json!("Move Forward")),
        ["/controls/forward"]
    );
}

#[test]
fn effort_rules_follow_the_jump_and_the_stamina_pool() {
    assert_eq!(
        problems(|value| value["jump"] = json!({"kind": "none"})),
        ["/climb", "/vault"]
    );
    assert_eq!(
        problems(|value| value["stamina"] = json!({"kind": "none"})),
        [
            "/jump/stamina_cost",
            "/climb/stamina_cost",
            "/vault/stamina_cost",
            "/tiers/0/stamina_per_second",
            "/tiers/1/stamina_per_second"
        ]
    );
    assert_eq!(
        problems(|value| value["stamina"]["ready_at"] = json!(150)),
        ["/stamina/ready_at"]
    );
    assert_eq!(
        problems(|value| value["climb"]["max_height"] = json!(0.2)),
        ["/climb/max_height"]
    );
}

#[test]
fn schema_ranges_and_look_limits_are_checked() {
    assert_eq!(problems(|value| value["gravity"] = json!(0)), ["/gravity"]);
    assert_eq!(
        problems(|value| value["look"]["pitch_degrees"] = json!([40, -40])),
        ["/look/pitch_degrees"]
    );
    assert_eq!(
        problems(|value| value["air_control"] = json!(2)),
        ["/air_control"]
    );
    assert_eq!(
        problems(|value| value["kind"] = json!("steelgum.sound-bank")).len(),
        1
    );
}

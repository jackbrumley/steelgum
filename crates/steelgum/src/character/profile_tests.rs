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
    // Four moves, two stance toggles, sprint, the aim lock, jump, the
    // breath drain's two actions and free look.
    assert_eq!(profile.actions().len(), 12);
    assert_eq!(
        profile.drain("breath").map(|drain| drain.max_seconds),
        Some(3.)
    );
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
            "/tiers/1/stamina_per_second",
            "/drains/0"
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

#[test]
fn tier_rules_keep_the_base_tier_unrestricted_and_name_known_tiers() {
    assert_eq!(
        problems(|value| {
            value["tiers"][0]["directions"] = json!({"kind": "cone", "max_degrees": 45});
        }),
        ["/tiers/0/directions"]
    );
    assert_eq!(
        problems(|value| value["controls"]["tier_locks"]["walk"] = json!(["aim"])),
        ["/controls/tier_locks/walk"]
    );
    assert_eq!(
        problems(|value| value["controls"]["tier_locks"]["run"] = json!(["aim"])),
        ["/controls/tier_locks/run"]
    );
    assert_eq!(
        problems(|value| value["controls"]["tier_locks"]["sprint"] = json!([])),
        ["/controls/tier_locks/sprint"]
    );
    assert_eq!(
        problems(|value| value["controls"]["tier_locks"]["sprint"] = json!(["aim", "aim"])),
        ["/controls/tier_locks/sprint/1"]
    );
    assert_eq!(
        problems(|value| {
            value["tiers"][1]["directions"] = json!({"kind": "cone", "max_degrees": 200});
        }),
        ["/tiers/1/directions/max_degrees"]
    );
}

#[test]
fn drains_need_stable_unique_ids_distinct_actions_and_limits() {
    let breath =
        || json!({"id": "breath", "actions": ["aim"], "stamina_per_second": 10, "max_seconds": 3});
    assert_eq!(
        problems(|value| value["drains"].as_array_mut().unwrap().push(breath())),
        ["/drains/1/id"]
    );
    assert_eq!(
        problems(|value| value["drains"][0]["id"] = json!("Hold Breath")),
        ["/drains/0/id"]
    );
    assert_eq!(
        problems(|value| value["drains"][0]["actions"] = json!(["aim", "aim"])),
        ["/drains/0/actions/1"]
    );
    assert_eq!(
        problems(|value| value["drains"][0]["actions"] = json!([])),
        ["/drains/0/actions"]
    );
    assert_eq!(
        problems(|value| value["drains"][0]["max_seconds"] = json!(0)),
        ["/drains/0/max_seconds"]
    );
    assert_eq!(
        problems(|value| value["drains"][0]["actions"][0] = json!("Aim Down")),
        ["/drains/0/actions/0"]
    );
}

#[test]
fn a_version_1_profile_is_refused_and_upgrades_to_unrestricted_tiers() {
    let before =
        include_str!("../../../../schemas/steelgum.character-profile/v1-to-v2.before.json");
    let refused = parse_profile(before, Path::new("old.json")).expect_err("version 1 is refused");
    assert!(refused.contains("--upgrade-project"), "{refused}");
    let kind = engine_kind::<CharacterProfile>().expect("the kind is registered");
    let value: Value = serde_json::from_str(before).expect("the fixture parses");
    let context = crate::kinds::MigrationContext {
        document: Path::new("old.json"),
    };
    let upgraded = kind.upgrade(value, &context).expect("version 1 upgrades");
    assert_eq!(upgraded.migrated_from, Some(1));
    let upgraded = parse_profile(&upgraded.value.to_string(), Path::new("old.json"))
        .expect("the upgraded profile is valid");
    assert!(
        upgraded
            .tiers
            .iter()
            .all(|tier| tier.directions == TierDirections::Any)
    );
    assert!(upgraded.controls.tier_locks.is_empty() && upgraded.drains.is_empty());
}

#[test]
fn a_version_2_profile_upgrades_with_free_look_off() {
    let before =
        include_str!("../../../../schemas/steelgum.character-profile/v2-to-v3.before.json");
    assert!(parse_profile(before, Path::new("old.json")).is_err());
    let kind = engine_kind::<CharacterProfile>().expect("the kind is registered");
    let context = crate::kinds::MigrationContext {
        document: Path::new("old.json"),
    };
    let value: Value = serde_json::from_str(before).expect("the fixture parses");
    let upgraded = kind.upgrade(value, &context).expect("version 2 upgrades");
    assert_eq!(upgraded.migrated_from, Some(2));
    let upgraded = parse_profile(&upgraded.value.to_string(), Path::new("old.json"))
        .expect("the upgraded profile is valid");
    assert!(matches!(
        upgraded.look,
        Look::Free {
            free_look: FreeLook::None,
            ..
        }
    ));
}

#[test]
fn free_look_needs_a_head_pitch_range_around_ahead() {
    assert_eq!(
        problems(|value| value["look"]["free_look"]["pitch_degrees"] = json!([5, 30])),
        ["/look/free_look/pitch_degrees"]
    );
    assert_eq!(
        problems(|value| value["look"]["free_look"]["action"] = json!("Free Look")),
        ["/look/free_look/action"]
    );
}

use schemars::JsonSchema;
use serde_json::json;

use super::*;

#[derive(JsonSchema)]
#[serde(rename_all = "snake_case")]
#[expect(dead_code, reason = "only the derived schema is used")]
enum Stance {
    Stand,
    Crouch,
    Prone,
}

#[derive(JsonSchema)]
#[expect(dead_code, reason = "only the derived schema is used")]
struct EquipInput {
    item: String,
}

const POSITION: StateKey<[f32; 3]> = StateKey::new("player.position", "Feet in world space.");
const STANCE: StateKey<Stance> = StateKey::new("player.stance", "How the player stands.");
const COUNT: StateKey<u32> = StateKey::new("inventory.count", "Items carried.");
const EQUIP: CommandKey<EquipInput> = CommandKey::new("equip", "Equip an item from the rack.");

fn declaration() -> GameDeclaration {
    let mut builder = DeclarationBuilder::default();
    builder
        .offscreen(true)
        .shot_field(
            PropertyDefinition::choice("view", "View", &["first_person", "third_person"])
                .described("The play camera."),
        )
        .orbit_target("feet")
        .motion("walk")
        .state(POSITION)
        .state(STANCE)
        .state(COUNT)
        .command(EQUIP)
        .clip_parameter::<f32>("duration", "Duration", "Seconds of the clip.")
        .tool::<EquipInput>("equip", "Equip", "Equip an item.", ToolTier::ActLive);
    builder.build().unwrap()
}

#[test]
fn the_builder_derives_each_state_schema_from_its_type() {
    let declaration = declaration();
    let position = &declaration.state["player.position"];
    assert_eq!(position.description, "Feet in world space.");
    assert_eq!(position.schema["type"], "array");
    assert_eq!(position.schema["minItems"], 3);
    let stance = &declaration.state["player.stance"].schema;
    assert_eq!(stance["enum"], json!(["stand", "crouch", "prone"]));
    assert_eq!(
        declaration.state["inventory.count"].schema["type"],
        "integer"
    );
    assert_eq!(declaration.tools[0].tier, ToolTier::ActLive);
    assert_eq!(declaration.tools[0].input["required"], json!(["item"]));
}

#[test]
fn a_declaration_round_trips_through_describe_json() {
    let declaration = declaration();
    let text = serde_json::to_string(&declaration).unwrap();
    assert!(text.contains(r#""tier":"act-live""#));
    assert_eq!(GameDeclaration::parse(&text).unwrap(), declaration);
    let described = declaration.describe();
    assert_eq!(
        described["state_schema"]["properties"]["player.position"]["description"],
        "Feet in world space."
    );
    assert_eq!(
        described["shot_fields_schema"]["properties"]["view"]["enum"],
        json!(["first_person", "third_person"])
    );
    // The declaration document has its own schema for editors.
    assert!(GameDeclaration::schema()["properties"]["state"].is_object());
}

#[test]
fn published_state_is_checked_against_its_schema() {
    let declaration = declaration();
    let good = json!({"player.position": [1.0, 0.0, -2.5], "player.stance": "crouch",
                      "inventory.count": 3});
    assert!(
        declaration
            .check_state(good.as_object().unwrap())
            .is_empty()
    );
    let bad = json!({"player.position": [1.0, 0.0], "player.stance": "kneel",
                     "inventory.count": -1, "player.speed": 2});
    let problems = declaration.check_state(bad.as_object().unwrap());
    let pointers: Vec<_> = problems.iter().map(|p| p.pointer.as_str()).collect();
    assert!(pointers.contains(&"/player.position"), "{problems:?}");
    assert!(pointers.contains(&"/player.stance"), "{problems:?}");
    assert!(pointers.contains(&"/inventory.count"), "{problems:?}");
    let undeclared = problems
        .iter()
        .find(|p| p.pointer == "/player.speed")
        .unwrap();
    assert!(undeclared.message.contains("not a state key"));
}

#[test]
fn the_builder_reports_every_problem_with_its_pointer() {
    let mut builder = DeclarationBuilder::default();
    builder
        .state(POSITION)
        .state(POSITION)
        .state(StateKey::<bool>::new("Player.Open", ""))
        .shot_field(PropertyDefinition::flag("aim", "Aim"))
        .orbit_target("feet")
        .orbit_target("feet")
        .tool::<u8>("act", "", "", ToolTier::Read);
    let error = builder.build().unwrap_err();
    let pointers: Vec<_> = error.problems.iter().map(|p| p.pointer.as_str()).collect();
    for expected in [
        "/state/player.position",
        "/state/Player.Open",
        "/shot_fields/0/id",
        "/capture/orbit_targets",
        "/tools/0/label",
        "/tools/0/description",
    ] {
        assert!(pointers.contains(&expected), "{expected} in {pointers:?}");
    }
    assert!(error.to_string().contains("declared twice"));
}

#[test]
fn commands_carry_a_derived_argument_schema() {
    let declaration = declaration();
    let equip = &declaration.commands["equip"];
    assert_eq!(equip.description, "Equip an item from the rack.");
    assert_eq!(equip.schema["required"], json!(["item"]));
    assert!(GameDeclaration::schema()["properties"]["commands"].is_object());
    assert!(
        declaration
            .check_command("equip", &json!({"item": "rifle"}))
            .is_ok()
    );
    let wrong = declaration
        .check_command("equip", &json!({"item": 3}))
        .unwrap_err();
    assert_eq!(wrong[0].pointer, "/item", "{wrong:?}");
    let unknown = declaration.check_command("reload", &json!({})).unwrap_err();
    assert!(
        unknown[0]
            .message
            .contains("\"reload\" is not a command this game declares; it declares equip"),
        "{unknown:?}"
    );
}

#[test]
fn bad_command_declarations_are_reported_at_their_pointers() {
    let mut builder = DeclarationBuilder::default();
    builder
        .command(EQUIP)
        .command(EQUIP)
        .command(CommandKey::<u8>::new("Equip Now", ""));
    let error = builder.build().unwrap_err();
    let pointers: Vec<_> = error.problems.iter().map(|p| p.pointer.as_str()).collect();
    for expected in [
        "/commands/equip",
        "/commands/Equip Now",
        "/commands/Equip Now/description",
    ] {
        assert!(pointers.contains(&expected), "{expected} in {pointers:?}");
    }
    let bad_schema = GameDeclaration::parse(
        r#"{"version": 1, "commands": {"equip": {"description": "Equip.",
            "schema": {"type": "string", "pattern": "x"}}}}"#,
    )
    .unwrap_err();
    assert_eq!(bad_schema.problems[0].pointer, "/commands/equip/schema");
}

#[test]
fn state_keys_are_dotted_stable_ids() {
    for key in ["player.position", "doors-opened", "a.b_c.d-1"] {
        assert!(valid_state_key(key), "{key}");
    }
    for key in ["", "player.", ".x", "Player", "a/b", &"x".repeat(65)] {
        assert!(!valid_state_key(key), "{key}");
    }
}

#[test]
fn parse_refuses_newer_and_unversioned_declarations() {
    let newer = GameDeclaration::parse(r#"{"version": 2}"#).unwrap_err();
    assert!(newer.to_string().contains("newer than this Steelgum"));
    let missing = GameDeclaration::parse(r#"{"state": {}}"#).unwrap_err();
    assert_eq!(missing.problems[0].pointer, "/version");
    let unknown = GameDeclaration::parse(r#"{"version": 1, "extra": 1}"#).unwrap_err();
    assert!(unknown.to_string().contains("extra"));
    let bad_schema = GameDeclaration::parse(
        r#"{"version": 1, "state": {"name": {"schema": {"type": "string", "pattern": "x"}}}}"#,
    )
    .unwrap_err();
    assert_eq!(bad_schema.problems[0].pointer, "/state/name/schema");
}

#[test]
fn the_capture_interface_migrates_both_ways() {
    let declaration = declaration();
    let interface = declaration.capture_interface();
    assert_eq!(interface.version, 2);
    assert!(interface.offscreen);
    assert_eq!(interface.orbit_targets, ["feet"]);
    // A version 2 runner's interface reads as a declaration with no state.
    let migrated = GameDeclaration::from_capture_interface(interface);
    assert!(migrated.problems().is_empty());
    assert!(migrated.state.is_empty());
    assert_eq!(migrated.shot_fields, declaration.shot_fields);
    assert_eq!(migrated.capture, declaration.capture);
}

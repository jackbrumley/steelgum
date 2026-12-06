use serde_json::json;

use super::*;
use crate::json_schema::{check_schema, validate};

/// A level with walls, groups that list walls, and per-wall densities.
fn level_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "walls": {"type": "array", "items": {"$ref": "#/$defs/wall"}},
            "groups": {"type": "array", "items": {"$ref": "#/$defs/group"}},
            "densities": {
                "type": "object",
                "propertyNames": {"type": "string", "x-steelgum-ref": "object"},
                "additionalProperties": {"type": "number"}
            },
            "finish": {
                "anyOf": [
                    {"type": "string", "x-steelgum-ref": "material"},
                    {"type": "null"}
                ]
            }
        },
        "$defs": {
            "wall": {
                "type": "object",
                "x-steelgum-record": "object",
                "required": ["id", "uuid"],
                "properties": {
                    "id": {"type": "string"},
                    "uuid": {"$ref": "#/$defs/uuid"},
                    "material": {"type": ["string", "null"], "x-steelgum-ref": "material"}
                }
            },
            "group": {
                "type": "object",
                "x-steelgum-record": "object",
                "required": ["id", "uuid", "members"],
                "properties": {
                    "id": {"type": "string"},
                    "uuid": {"type": "string"},
                    "members": {"type": "array", "items": {"type": "string", "x-steelgum-ref": "object"}},
                    "children": {"type": "array", "items": {"$ref": "#/$defs/group"}}
                }
            },
            "uuid": {"type": "string", "minLength": 36, "maxLength": 36}
        }
    })
}

fn site(pointer: &str, role: SiteRole, kind: IdKind) -> IdentitySite {
    IdentitySite {
        pointer: pointer.to_owned(),
        role,
        kind,
    }
}

const WALL_UUID: &str = "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f";
const GROUP_UUID: &str = "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e10";
const INNER_UUID: &str = "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e11";

#[test]
fn a_schema_with_identity_keywords_passes_the_schema_check() {
    check_schema(&level_schema()).unwrap();
}

#[test]
fn lists_every_record_and_reference_with_its_pointer() {
    let schema = level_schema();
    let level = json!({
        "walls": [{"id": "west", "uuid": WALL_UUID, "material": "paint"}],
        "groups": [{
            "id": "outer", "uuid": GROUP_UUID, "members": ["west"],
            "children": [{"id": "inner", "uuid": INNER_UUID, "members": ["west"]}]
        }],
        "densities": {"west": 2.5},
        "finish": "concrete"
    });
    validate(&schema, &level).unwrap();
    let mut found = sites(&schema, &level);
    found.sort_by(|a, b| a.pointer.cmp(&b.pointer));
    assert_eq!(
        found,
        [
            site("/densities/west", SiteRole::ReferenceKey, IdKind::Object),
            site("/finish", SiteRole::Reference, IdKind::Material),
            site("/groups/0", SiteRole::Record, IdKind::Object),
            site("/groups/0/children/0", SiteRole::Record, IdKind::Object),
            site(
                "/groups/0/children/0/members/0",
                SiteRole::Reference,
                IdKind::Object
            ),
            site("/groups/0/members/0", SiteRole::Reference, IdKind::Object),
            site("/walls/0", SiteRole::Record, IdKind::Object),
            site("/walls/0/material", SiteRole::Reference, IdKind::Material),
        ]
    );
}

#[test]
fn an_unset_optional_reference_is_not_a_site() {
    let schema = level_schema();
    let level = json!({
        "walls": [{"id": "west", "uuid": WALL_UUID, "material": null}],
        "finish": null
    });
    validate(&schema, &level).unwrap();
    assert_eq!(
        sites(&schema, &level),
        [site("/walls/0", SiteRole::Record, IdKind::Object)]
    );
}

#[test]
fn rejects_a_kind_steelgum_does_not_know_with_its_schema_path() {
    let mut schema = level_schema();
    schema["$defs"]["wall"]["x-steelgum-record"] = json!("wall");
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.starts_with("/$defs/wall/x-steelgum-record: \"wall\" is not a record kind"),
        "{error}"
    );
    assert!(
        error.contains("material"),
        "lists the accepted kinds: {error}"
    );

    let mut schema = level_schema();
    schema["properties"]["finish"]["anyOf"][0]["x-steelgum-ref"] = json!(3);
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.starts_with("/properties/finish/anyOf/0/x-steelgum-ref: 3 is not a record kind"),
        "{error}"
    );
}

#[test]
fn rejects_a_record_without_a_required_id_and_uuid() {
    let mut schema = level_schema();
    schema["$defs"]["wall"]["required"] = json!(["id"]);
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.starts_with("/$defs/wall: a record needs a required string field \"uuid\""),
        "{error}"
    );

    let mut schema = level_schema();
    schema["$defs"]["group"]["properties"]["id"] = json!({"type": "integer"});
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.contains("a record needs a required string field \"id\""),
        "{error}"
    );

    let mut schema = level_schema();
    schema["$defs"]["wall"]["type"] = json!("array");
    let error = check_schema(&schema).unwrap_err();
    assert!(error.contains("type is not \"object\""), "{error}");
}

#[test]
fn rejects_a_reference_that_is_not_a_string_or_also_a_record() {
    let schema = json!({"type": "integer", "x-steelgum-ref": "material"});
    let error = check_schema(&schema).unwrap_err();
    assert!(error.contains("not a string"), "{error}");

    let schema = json!({
        "type": "object",
        "x-steelgum-record": "object",
        "x-steelgum-ref": "object"
    });
    let error = check_schema(&schema).unwrap_err();
    assert!(error.contains("cannot hold both"), "{error}");
}

#[test]
fn still_rejects_other_extension_keywords() {
    let error = check_schema(&json!({"type": "string", "x-steelgum-label": "object"})).unwrap_err();
    assert!(
        error.contains("unsupported JSON Schema keyword \"x-steelgum-label\""),
        "{error}"
    );
}

#[test]
fn rejects_a_record_mark_on_a_kind_without_an_entry_uuid() {
    // A key has no UUID at all.
    let mut schema = level_schema();
    schema["$defs"]["wall"]["x-steelgum-record"] = json!("game_setting");
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.starts_with("/$defs/wall/x-steelgum-record: a game setting is a key, not a record"),
        "{error}"
    );

    // A scene keeps its UUID at the top of its own file, labelled by its path.
    let mut schema = level_schema();
    schema["$defs"]["wall"]["x-steelgum-record"] = json!("scene");
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.contains("a scene file keeps its UUID at the top of its own file"),
        "{error}"
    );

    // A project file keeps its UUID in a sidecar.
    let mut schema = level_schema();
    schema["$defs"]["wall"]["x-steelgum-record"] = json!("asset");
    let error = check_schema(&schema).unwrap_err();
    assert!(error.contains("in a `.uid` sidecar file"), "{error}");
}

#[test]
fn references_name_kinds_with_a_uuid_including_files() {
    for kind in ["scene", "asset", "input_action", "screen"] {
        let schema = json!({"type": "string", "x-steelgum-ref": kind});
        check_schema(&schema).unwrap_or_else(|error| panic!("{kind}: {error}"));
    }

    let schema = json!({"type": "string", "x-steelgum-ref": "screen_action"});
    let error = check_schema(&schema).unwrap_err();
    assert!(
        error.starts_with("/x-steelgum-ref: a screen action is a key, not a record"),
        "{error}"
    );
}

/// A record whose `uuid` uses the identity module's type, as kinds will
/// declare it once their formats carry UUIDs.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[schemars(extend("x-steelgum-record" = "material"))]
struct TypedRecord {
    id: String,
    uuid: crate::identity::Uuid,
}

#[test]
fn a_record_may_type_its_uuid_as_an_identity_uuid() {
    let schema = schemars::schema_for!(TypedRecord).to_value();
    assert_eq!(schema["properties"]["uuid"]["type"], "string");
    assert_eq!(schema["properties"]["uuid"]["format"], "uuid");
    check_schema(&schema).unwrap();

    let record = json!({"id": "glass", "uuid": WALL_UUID});
    validate(&schema, &record).unwrap();
    assert_eq!(
        sites(&schema, &record),
        [site("", SiteRole::Record, IdKind::Material)]
    );
    let typed: TypedRecord = serde_json::from_value(record).unwrap();
    assert_eq!(typed.id, "glass");
    assert_eq!(typed.uuid, crate::identity::Uuid::parse(WALL_UUID).unwrap());
}

#[test]
fn an_unsettled_document_lists_its_labels_and_new_records() {
    // A record without its uuid inside an optional section, naming its
    // material by label: the edit has not minted or resolved them yet.
    let schema = json!({
        "type": "object",
        "properties": {"section": {"anyOf": [{"$ref": "#/$defs/section"}, {"type": "null"}]}},
        "$defs": {
            "section": {"type": "object", "properties": {
                "walls": {"type": "array", "items": {"$ref": "#/$defs/wall"}}
            }},
            "wall": {
                "type": "object",
                "x-steelgum-record": "object",
                "required": ["id", "uuid"],
                "properties": {
                    "id": {"type": "string"},
                    "uuid": {"type": "string", "minLength": 36, "maxLength": 36},
                    "material": {"type": "string", "minLength": 36, "maxLength": 36, "format": "uuid", "x-steelgum-ref": "material"}
                }
            }
        }
    });
    check_schema(&schema).unwrap();
    let value = json!({"section": {"walls": [{"id": "north", "material": "brick"}]}});
    assert!(
        sites(&schema, &value).is_empty(),
        "the choice does not match"
    );
    assert_eq!(
        unsettled_sites(&schema, &value),
        [
            site("/section/walls/0", SiteRole::Record, IdKind::Object),
            site(
                "/section/walls/0/material",
                SiteRole::Reference,
                IdKind::Material
            ),
        ]
    );
}

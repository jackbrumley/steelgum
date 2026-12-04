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

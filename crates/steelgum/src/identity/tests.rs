use super::*;

/// A version 7 UUID, as a tool would mint for a project.
const PROJECT: &str = "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f";
/// A version 5 UUID derived from `PROJECT` (see `derives_rfc_version_5`).
const DERIVED: &str = "23910aeb-6046-51ad-bed2-9618ba10bf22";

fn project() -> Uuid {
    Uuid::parse(PROJECT).unwrap()
}

#[test]
fn parses_canonical_version_7_and_5_and_writes_them_back_unchanged() {
    for text in [PROJECT, DERIVED] {
        assert_eq!(Uuid::parse(text).unwrap().to_string(), text);
    }
}

#[test]
fn rejects_every_other_text_form() {
    let other_forms = [
        "01938A4E-7C2F-7B31-9D4E-5A6B7C8D9E0F",
        "{01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f}",
        "urn:uuid:01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f",
        "01938a4e7c2f7b319d4e5a6b7c8d9e0f",
        "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0",
        " 01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f",
        "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0g",
        "",
    ];
    for text in other_forms {
        assert_eq!(
            Uuid::parse(text),
            Err(IdentityError::NotCanonical(text.to_owned())),
            "{text:?}"
        );
    }
}

#[test]
fn rejects_nil_max_other_versions_and_variants() {
    let nil = "00000000-0000-0000-0000-000000000000";
    assert_eq!(Uuid::parse(nil), Err(IdentityError::Nil(nil.to_owned())));
    let max = "ffffffff-ffff-ffff-ffff-ffffffffffff";
    assert_eq!(Uuid::parse(max), Err(IdentityError::Max(max.to_owned())));
    let version_4 = "9f8e7d6c-5b4a-4c3d-8e2f-1a0b9c8d7e6f";
    assert_eq!(
        Uuid::parse(version_4),
        Err(IdentityError::UnsupportedVersion {
            text: version_4.to_owned(),
            version: 4
        })
    );
    let microsoft_variant = "01938a4e-7c2f-7b31-cd4e-5a6b7c8d9e0f";
    assert_eq!(
        Uuid::parse(microsoft_variant),
        Err(IdentityError::UnsupportedVariant(
            microsoft_variant.to_owned()
        ))
    );
}

#[test]
fn mints_distinct_version_7_uuids_that_parse_back() {
    let first = Uuid::mint();
    let second = Uuid::mint();
    assert_ne!(first, second);
    for minted in [first, second] {
        let text = minted.to_string();
        assert_eq!(text.as_bytes()[14], b'7', "version digit of {text}");
        assert_eq!(Uuid::parse(&text), Ok(minted));
    }
}

/// The expected values come from Python's `uuid.uuid5`, an independent
/// RFC 9562 implementation.
#[test]
fn derives_rfc_version_5() {
    let door = Uuid::derive(project(), "object", Some("scenes/ground.json"), "door");
    assert_eq!(door.to_string(), DERIVED);
    let brick = Uuid::derive(project(), "material", None, "brick");
    assert_eq!(brick.to_string(), "7db314b7-ed9a-5565-8715-a5ccf6e20b00");
}

#[test]
fn derivation_depends_on_every_input() {
    let base = Uuid::derive(project(), "object", Some("scenes/a.json"), "door");
    let other_project = Uuid::parse(DERIVED).unwrap();
    let variations = [
        Uuid::derive(other_project, "object", Some("scenes/a.json"), "door"),
        Uuid::derive(project(), "material", Some("scenes/a.json"), "door"),
        Uuid::derive(project(), "object", Some("scenes/b.json"), "door"),
        Uuid::derive(project(), "object", Some("scenes/a.json"), "gate"),
        Uuid::derive(project(), "object", None, "door"),
    ];
    for variation in variations {
        assert_ne!(variation, base);
    }
    assert_eq!(
        Uuid::derive(project(), "object", Some("scenes/a.json"), "door"),
        base
    );
}

#[test]
fn serde_uses_the_strict_text_form() {
    let uuid: Uuid = serde_json::from_str(&format!("{PROJECT:?}")).unwrap();
    assert_eq!(uuid, project());
    assert_eq!(
        serde_json::to_string(&uuid).unwrap(),
        format!("{PROJECT:?}")
    );
    let upper = format!("{:?}", PROJECT.to_uppercase());
    assert!(serde_json::from_str::<Uuid>(&upper).is_err());
    assert!(serde_json::from_str::<Uuid>("42").is_err());
}

#[test]
fn labels_use_lowercase_letters_digits_hyphens_and_underscores() {
    for label in ["west-wall", "post_a", "a", "0", "door-2"] {
        assert!(valid_label(label), "{label:?}");
    }
    for label in ["", "West", "west wall", "west/wall", "wall.png", "é"] {
        assert!(!valid_label(label), "{label:?}");
    }
}

#[test]
fn file_stems_take_lowercase_letters_digits_and_hyphens() {
    for stem in [
        "front",
        "door-open-2",
        "00000000-0000-0000-0000-000000000000",
    ] {
        assert!(valid_file_stem(stem), "{stem:?}");
    }
    for stem in ["", "west_wall", "West", "door.png", "a/b", "é"] {
        assert!(!valid_file_stem(stem), "{stem:?}");
    }
}

#[test]
fn labels_must_not_look_like_uuids() {
    assert!(!valid_label(PROJECT));
    assert!(!valid_label("00000000-0000-0000-0000-000000000000"));
    // One character short of the shape is an ordinary label.
    assert!(valid_label("01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0"));
}

#[test]
fn lookup_reads_uuids_and_treats_everything_else_as_a_label() {
    assert_eq!(Lookup::parse(PROJECT), Ok(Lookup::Uuid(project())));
    assert_eq!(
        Lookup::parse("west-wall"),
        Ok(Lookup::Label("west-wall".into()))
    );
    assert_eq!(
        Lookup::parse("scenes/room.json"),
        Ok(Lookup::Label("scenes/room.json".into()))
    );
    assert_eq!(Lookup::parse(""), Err(IdentityError::EmptyLookup));
}

#[test]
fn lookup_rejects_uuid_shaped_text_that_is_not_a_record_uuid() {
    let upper = PROJECT.to_uppercase();
    assert_eq!(
        Lookup::parse(&upper),
        Err(IdentityError::NotCanonical(upper.clone()))
    );
    let version_4 = "9f8e7d6c-5b4a-4c3d-8e2f-1a0b9c8d7e6f";
    assert!(matches!(
        Lookup::parse(version_4),
        Err(IdentityError::UnsupportedVersion { version: 4, .. })
    ));
}

#[test]
fn json_schema_types_a_uuid_string_the_validator_accepts() {
    let schema = schemars::schema_for!(Uuid);
    let value = schema.as_value();
    assert_eq!(value["type"], "string");
    assert_eq!(value["format"], "uuid");
    assert_eq!(value["minLength"], 36);
    assert_eq!(value["maxLength"], 36);
    crate::json_schema::check_schema(value).unwrap();
}

/// Built in a `const` item, so this file only compiles while
/// [`Uuid::parse_const`] accepts a minted UUID at compile time.
const IN_SOURCE: Uuid = Uuid::parse_const(PROJECT);

#[test]
fn parses_a_version_7_uuid_written_in_source() {
    assert_eq!(IN_SOURCE, project());
    assert_eq!(IN_SOURCE.to_string(), PROJECT);
}

#[test]
#[should_panic(expected = "must be 36 lowercase hexadecimal characters")]
fn refuses_a_malformed_uuid_in_source() {
    Uuid::parse_const("01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0");
}

#[test]
#[should_panic(expected = "must be 36 lowercase hexadecimal characters")]
fn refuses_an_uppercase_uuid_in_source() {
    Uuid::parse_const("01938A4E-7C2F-7B31-9D4E-5A6B7C8D9E0F");
}

#[test]
#[should_panic(expected = "must not be the nil UUID")]
fn refuses_the_nil_uuid_in_source() {
    Uuid::parse_const("00000000-0000-0000-0000-000000000000");
}

#[test]
#[should_panic(expected = "must be version 7")]
fn refuses_a_derived_version_5_uuid_in_source() {
    Uuid::parse_const(DERIVED);
}

#[test]
#[should_panic(expected = "must be version 7")]
fn refuses_the_max_uuid_in_source() {
    Uuid::parse_const("ffffffff-ffff-ffff-ffff-ffffffffffff");
}

#[test]
#[should_panic(expected = "must have the RFC 9562 variant bits")]
fn refuses_a_version_7_uuid_with_another_variant_in_source() {
    Uuid::parse_const("01938a4e-7c2f-7b31-cd4e-5a6b7c8d9e0f");
}

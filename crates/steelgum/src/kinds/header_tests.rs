use serde_json::json;

use super::header::{FileHeader, HeaderError, Unheaded, stored_version};

const KIND: &str = "steelgum.test-routes";

#[test]
fn reads_a_full_header() {
    assert_eq!(
        FileHeader::read(&json!({"kind": KIND, "version": 2, "steps": []})),
        Ok(FileHeader {
            kind: KIND.into(),
            version: 2
        })
    );
}

#[test]
fn a_full_header_needs_both_fields_well_formed() {
    let read = |value| FileHeader::read(&value).unwrap_err();
    assert_eq!(read(json!([])), HeaderError::NotAnObject);
    assert_eq!(read(json!({"version": 2})), HeaderError::MissingKind);
    assert_eq!(read(json!({"kind": KIND})), HeaderError::MissingVersion);
    assert_eq!(
        read(json!({"kind": 3, "version": 2})),
        HeaderError::MalformedKind(json!(3))
    );
    for version in [json!(0), json!(-1), json!(1.5), json!("2")] {
        assert_eq!(
            read(json!({"kind": KIND, "version": version.clone()})),
            HeaderError::MalformedVersion(version)
        );
    }
}

#[test]
fn a_kind_without_unheaded_versions_never_assumes_one() {
    let stored = |value| stored_version(KIND, Unheaded::None, &value);
    assert_eq!(stored(json!({"kind": KIND, "version": 3})), Ok(3));
    assert_eq!(stored(json!({})), Err(HeaderError::MissingKind));
    assert_eq!(stored(json!({"version": 1})), Err(HeaderError::MissingKind));
    assert_eq!(
        stored(json!({"kind": "steelgum.other", "version": 1})),
        Err(HeaderError::WrongKind {
            expected: KIND.into(),
            found: "steelgum.other".into()
        })
    );
}

#[test]
fn version_only_files_name_their_version() {
    let unheaded = Unheaded::VersionOnly { through: 2 };
    let stored = |value| stored_version(KIND, unheaded, &value);
    assert_eq!(stored(json!({"version": 2})), Ok(2));
    assert_eq!(stored(json!({})), Err(HeaderError::MissingVersion));
    assert_eq!(stored(json!({"version": 3})), Err(HeaderError::MissingKind));
    assert_eq!(
        stored(json!({"kind": KIND, "version": 2})),
        Err(HeaderError::UnexpectedKind { version: 2 })
    );
    assert_eq!(stored(json!({"kind": KIND, "version": 3})), Ok(3));
}

#[test]
fn a_bare_first_version_is_recognised_only_by_its_kind() {
    let unheaded = Unheaded::Bare { through: 2 };
    let stored = |value| stored_version(KIND, unheaded, &value);
    assert_eq!(stored(json!({"steps": []})), Ok(1));
    assert_eq!(stored(json!({"version": 2})), Ok(2));
    assert_eq!(stored(json!({"version": 1})), Err(HeaderError::MissingKind));
    assert_eq!(stored(json!({"version": 3})), Err(HeaderError::MissingKind));
}

#[test]
fn errors_name_the_field_and_the_upgrade() {
    let older = HeaderError::Older {
        kind: KIND.into(),
        version: 1,
        current: 2,
    };
    assert_eq!(older.pointer(), "/version");
    assert!(
        older.to_string().contains(super::UPGRADE_COMMAND),
        "{older}"
    );
    let newer = HeaderError::Newer {
        kind: KIND.into(),
        version: 3,
        current: 2,
    };
    assert!(newer.to_string().contains("Update Steelgum"), "{newer}");
    assert_eq!(HeaderError::MissingKind.pointer(), "/kind");
}

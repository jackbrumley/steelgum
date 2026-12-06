use super::KindId;

/// Built in a `const` item, so this file only compiles while the check
/// accepts a well-formed ID at compile time.
const SCENE: KindId = KindId::new("steelgum.scene");

#[test]
fn keeps_a_well_formed_id_as_written() {
    assert_eq!(SCENE.as_str(), "steelgum.scene");
    assert_eq!(SCENE.to_string(), "steelgum.scene");
    for id in ["steelgum.surface-materials", "steelgum.test_2"] {
        assert_eq!(KindId::new(id).as_str(), id);
    }
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_another_namespace() {
    KindId::new("game.scene");
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_an_empty_name() {
    KindId::new("steelgum.");
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_the_bare_namespace() {
    KindId::new("steelgum");
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_a_missing_dot() {
    KindId::new("steelgumscene");
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_uppercase_in_the_name() {
    KindId::new("steelgum.Scene");
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_a_dot_in_the_name() {
    KindId::new("steelgum.scene.v2");
}

#[test]
#[should_panic(expected = "an engine kind ID must be `steelgum.NAME`")]
fn refuses_a_uuid_shaped_name() {
    KindId::new("steelgum.01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f");
}

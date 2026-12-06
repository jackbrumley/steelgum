//! Manifests for tests across the crate.

/// The project UUID test manifests use.
pub const UUID: &str = "01900000-0000-7000-8000-000000000000";
/// The header members of a current manifest, to start a test manifest's
/// object with: `{HEADER,"name":...}`.
pub const HEADER: &str =
    r#""kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000""#;

/// A version 1 manifest raised by the real migration, with [`UUID`] as
/// its project UUID when it has none. Tests write records by label this
/// way and get the UUIDs the migration derives.
pub fn upgrade(version_1: &str) -> String {
    use crate::kinds::{MigrationContext, engine_kind};
    let mut value: serde_json::Value =
        serde_json::from_str(version_1).expect("a JSON test manifest");
    let object = value.as_object_mut().expect("a manifest object");
    object.entry("uuid").or_insert_with(|| UUID.into());
    let context = MigrationContext::without_project(std::path::Path::new(super::MANIFEST_FILE));
    let upgraded = engine_kind::<super::ProjectManifest>()
        .expect("the engine kinds register")
        .upgrade(value, &context)
        .expect("the test manifest upgrades");
    upgraded.value.to_string()
}

/// The UUID the migration derives for a record with this label.
pub fn derived(kind: &str, scope: Option<&str>, label: &str) -> crate::identity::Uuid {
    let project = crate::identity::Uuid::parse(UUID).expect("a valid test UUID");
    crate::identity::Uuid::derive(project, kind, scope, label)
}

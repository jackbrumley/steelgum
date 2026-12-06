//! Scene fixtures for tests: a scene written in an older version, raised
//! to the current one through the registered migration steps, as the
//! project upgrade does. Loaders never do this; only tests call it, with
//! the `test-support` feature.
//!
//! Every UUID the migration gives derives from
//! [`crate::kinds::history::FIXTURE_PROJECT`] and the scene's path, so
//! [`object`] and [`scene`] name the same records in assertions.

use std::path::Path;

use crate::identity::Uuid;
use crate::kinds::MigrationContext;
use crate::kinds::history::FIXTURE_PROJECT;

/// The project UUID every fixture derives from.
pub fn project() -> Uuid {
    Uuid::parse(FIXTURE_PROJECT).expect("the fixture project UUID is valid")
}

/// Raise `older`, a scene of version 1 to 6 at the project-relative
/// `path`, to the current version, keeping the text of everything the
/// migration leaves unchanged. Panics on a scene the migration refuses,
/// which is a defect in the test.
pub fn upgrade(older: &str, path: impl AsRef<Path>) -> String {
    let value: serde_json::Value = serde_json::from_str(older).expect("the fixture scene is JSON");
    let kind = crate::kinds::engine_kind::<crate::SceneDocument>().expect("scenes are registered");
    let context = MigrationContext::in_project(path.as_ref(), project());
    let upgraded = kind
        .upgrade(value, &context)
        .unwrap_or_else(|error| panic!("the fixture scene upgrades: {error}"));
    crate::scene_migration::write_upgraded(older, upgraded.value)
        .expect("the upgraded scene serializes")
}

/// The UUID [`upgrade`] gives the object or group `label` in the scene at `path`.
pub fn object(path: impl AsRef<Path>, label: &str) -> Uuid {
    crate::scene_migration::derived_object(project(), path.as_ref(), label)
}

/// The UUID [`upgrade`] gives the scene at `path`.
pub fn scene(path: impl AsRef<Path>) -> Uuid {
    crate::identity::files::derive(project(), path.as_ref())
}

/// Load `older`, a scene of version 1 to 6, as the scene at `scene.json`
/// would load once the project is upgraded.
pub fn load(older: &str) -> Result<crate::Scene, crate::SceneError> {
    crate::Scene::from_json(&upgrade(older, "scene.json"))
}

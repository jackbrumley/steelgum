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
    // A test of a scene the scene type cannot read keeps the value's order.
    kind.write_text(older, &upgraded.value).unwrap_or_else(|_| {
        use crate::json_text::{Node, Numbers, rewrite};
        rewrite(older, &Node::from_value(&upgraded.value), Numbers::Exact)
            .expect("the upgraded scene serializes")
    })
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

/// Raise `older`, a playtest route of version 1 (no header, scenes by path
/// and objects by label) at the project-relative `path`, to the current
/// version, as the project upgrade does. `scenes` lists each scene's
/// object labels, which the migration looks the route's objects up in.
/// Panics on a route the migration refuses, which is a defect in the test.
pub fn route(older: &str, path: impl AsRef<Path>, scenes: &[(&str, &[&str])]) -> String {
    let mut labels = crate::kinds::LabelIndex::default();
    for (scene, objects) in scenes {
        for object in *objects {
            labels.add(Path::new(scene), object);
        }
    }
    let value: serde_json::Value = serde_json::from_str(older).expect("the fixture route is JSON");
    let kind =
        crate::kinds::engine_kind::<crate::playtest::RouteInfo>().expect("routes are registered");
    let context = MigrationContext::in_project(path.as_ref(), project()).with_labels(&labels);
    let upgraded = kind
        .upgrade(value, &context)
        .unwrap_or_else(|error| panic!("the fixture route upgrades: {error}"));
    kind.write_text(older, &upgraded.value)
        .expect("the upgraded route serializes")
}

/// [`route`] with the object labels read from the fixture scenes `scenes`,
/// each a project-relative path and its scene text of any version.
pub fn route_among(older: &str, path: impl AsRef<Path>, scenes: &[(&str, &str)]) -> String {
    let labels = labels_among(scenes);
    let value: serde_json::Value = serde_json::from_str(older).expect("the fixture route is JSON");
    let kind =
        crate::kinds::engine_kind::<crate::playtest::RouteInfo>().expect("routes are registered");
    let context = MigrationContext::in_project(path.as_ref(), project()).with_labels(&labels);
    let upgraded = kind
        .upgrade(value, &context)
        .unwrap_or_else(|error| panic!("the fixture route upgrades: {error}"));
    kind.write_text(older, &upgraded.value)
        .expect("the upgraded route serializes")
}

/// The UUID [`scene`] gives `scenes/room.json`, the starting scene of most
/// test projects, for manifests written as JSON text.
pub const ROOM: &str = "2b07fb6b-87fe-5113-a764-17fb82174732";

/// Raise `older`, a version 1 `steelgum.json` (scenes by path, objects by
/// label), to the current version as the project upgrade does, with the
/// fixture project UUID when it has none. `scenes` gives each scene's
/// project-relative path and text of any version, whose object labels the
/// migration looks the manifest's objects up in. Panics on a manifest the
/// migration refuses, which is a defect in the test.
pub fn manifest(older: &str, scenes: &[(&str, &str)]) -> String {
    let labels = labels_among(scenes);
    let mut value: serde_json::Value =
        serde_json::from_str(older).expect("the fixture manifest is JSON");
    let object = value.as_object_mut().expect("a manifest object");
    object
        .entry("uuid")
        .or_insert_with(|| crate::kinds::history::FIXTURE_PROJECT.into());
    let kind = crate::kinds::engine_kind::<crate::project::ProjectManifest>()
        .expect("the manifest is registered");
    let context = MigrationContext::in_project(Path::new(crate::project::MANIFEST_FILE), project())
        .with_labels(&labels);
    let upgraded = kind
        .upgrade(value, &context)
        .unwrap_or_else(|error| panic!("the fixture manifest upgrades: {error}"));
    kind.write_text(older, &upgraded.value)
        .expect("the upgraded manifest serializes")
}

/// The object and group labels of each fixture scene, from its text.
fn labels_among(scenes: &[(&str, &str)]) -> crate::kinds::LabelIndex {
    let mut labels = crate::kinds::LabelIndex::default();
    for (scene, text) in scenes {
        let value: serde_json::Value =
            serde_json::from_str(text).expect("the fixture scene is JSON");
        for list in ["objects", "groups"] {
            for entry in value[list].as_array().into_iter().flatten() {
                if let Some(id) = entry["id"].as_str() {
                    labels.add(Path::new(scene), id);
                }
            }
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_room_constant_is_the_room_scene_uuid() {
        assert_eq!(super::scene("scenes/room.json").to_string(), super::ROOM);
    }
}

//! An edit of a document stored in an older version of its kind.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;
use crate::kinds::{EngineKind, KindContext, Migration, Problem};

/// Shipped as version 1 with the sun's strength in `sun`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Lighting {
    version: u32,
    sky: [u8; 3],
    sun_lux: f32,
}

impl EngineKind for Lighting {
    const ID: &'static str = "steelgum.test-lighting";
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Test lighting";
    const DESCRIPTION: &'static str = "A kind for migration tests.";
    const LOCATION: Location = Location::Fixed("lighting.json");

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: |value, _| {
                let object = value.as_object_mut().ok_or("expected an object")?;
                let sun = object.remove("sun").ok_or("missing sun")?;
                object.insert("sun_lux".into(), sun);
                Ok(())
            },
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }
}

const STORED: &str = "{\n  \"version\": 1,\n  \"sun\": 1000,\n  \"sky\": [10, 20, 30]\n}\n";

fn project() -> (tempfile::TempDir, KindRegistry) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join(MANIFEST_FILE),
        r#"{"version":1,"name":"Test","scene":"room.json","runner":null,"assets":null}"#,
    )
    .unwrap();
    std::fs::write(folder.path().join("lighting.json"), STORED).unwrap();
    let mut kinds = KindRegistry::default();
    kinds.register::<Lighting>().unwrap();
    (folder, kinds)
}

#[test]
fn an_edit_upgrades_an_older_document_and_keeps_its_layout() {
    let (folder, kinds) = project();
    let patch: Vec<PatchOp> =
        serde_json::from_value(json!([{"op": "replace", "path": "/sky/0", "value": 12}])).unwrap();
    let receipt = plan_in(
        &kinds,
        folder.path(),
        "lighting.json",
        Some(&fingerprint(STORED)),
        None,
        &patch,
    )
    .unwrap();
    assert_eq!(receipt.migrated_from, Some(1));
    assert_eq!(
        receipt.after,
        "{\n  \"version\": 2,\n  \"sky\": [12, 20, 30],\n  \"sun_lux\": 1000\n}\n"
    );
    assert_eq!(
        receipt.changes,
        [ValueChange {
            pointer: "/sky/0".into(),
            before: Some(json!(10)),
            after: Some(json!(12)),
        }]
    );
}

#[test]
fn refuses_a_document_newer_than_its_kind() {
    let (folder, kinds) = project();
    let newer = STORED.replace("\"version\": 1", "\"version\": 3");
    std::fs::write(folder.path().join("lighting.json"), &newer).unwrap();
    let patch: Vec<PatchOp> =
        serde_json::from_value(json!([{"op": "replace", "path": "/sky/0", "value": 12}])).unwrap();
    let error = plan_in(
        &kinds,
        folder.path(),
        "lighting.json",
        Some(&fingerprint(&newer)),
        None,
        &patch,
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("/version: version 3 is newer than this Steelgum reads (2)"),
        "{error}"
    );
}

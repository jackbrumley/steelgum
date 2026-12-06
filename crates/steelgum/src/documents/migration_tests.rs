//! Edits of documents stored in another version of their kind.

use crate::kinds::TextLayout;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;
use crate::kinds::{
    EngineKind, KindContext, KindId, Migration, Problem, Scope, UPGRADE_COMMAND, Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

/// Shipped as version 1 with the sun's strength in `sun`, and no `kind`.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Lighting {
    kind: String,
    version: u32,
    sky: [u8; 3],
    sun_lux: f32,
}

impl EngineKind for Lighting {
    const ID: KindId = KindId::new("steelgum.test-lighting");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Test lighting";
    const DESCRIPTION: &'static str = "A kind for migration tests.";
    const LOCATION: Location = Location::Fixed("lighting.json");
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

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

    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

const STORED: &str = "{\n  \"version\": 1,\n  \"sun\": 1000,\n  \"sky\": [10, 20, 30]\n}\n";

fn project() -> (tempfile::TempDir, KindRegistry) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join(MANIFEST_FILE),
        r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Test","scene":"room.json","runner":null,"assets":null}"#,
    )
    .unwrap();
    std::fs::write(folder.path().join("lighting.json"), STORED).unwrap();
    let mut kinds = KindRegistry::default();
    kinds.register::<Lighting>().unwrap();
    (folder, kinds)
}

fn edit_error(folder: &Path, kinds: &KindRegistry, text: &str) -> String {
    std::fs::write(folder.join("lighting.json"), text).unwrap();
    let patch: Vec<PatchOp> =
        serde_json::from_value(json!([{"op": "replace", "path": "/sky/0", "value": 12}])).unwrap();
    ErrorChain(
        &plan_in(
            kinds,
            folder,
            "lighting.json",
            Some(&fingerprint(text)),
            None,
            &patch,
        )
        .unwrap_err(),
    )
    .to_string()
}

#[test]
fn an_edit_refuses_an_older_document_and_names_the_upgrade() {
    let (folder, kinds) = project();
    let error = edit_error(folder.path(), &kinds, STORED);
    assert!(
        error.contains("/version: is steelgum.test-lighting version 1")
            && error.contains(UPGRADE_COMMAND),
        "{error}"
    );
}

#[test]
fn refuses_a_document_newer_than_its_kind() {
    let (folder, kinds) = project();
    let newer = "{\n  \"kind\": \"steelgum.test-lighting\",\n  \"version\": 3,\n  \"sun_lux\": 1000,\n  \"sky\": [10, 20, 30]\n}\n";
    let error = edit_error(folder.path(), &kinds, newer);
    assert!(
        error.contains(
            "/version: is steelgum.test-lighting version 3, newer than this Steelgum reads (2)"
        ),
        "{error}"
    );
}

#[test]
fn a_new_document_starts_with_its_full_header() {
    let (folder, kinds) = project();
    std::fs::remove_file(folder.path().join("lighting.json")).unwrap();
    let patch: Vec<PatchOp> = serde_json::from_value(json!([
        {"op": "add", "path": "/sky", "value": [1, 2, 3]},
        {"op": "add", "path": "/sun_lux", "value": 500}
    ]))
    .unwrap();
    let receipt = plan_in(&kinds, folder.path(), "lighting.json", None, None, &patch).unwrap();
    assert!(
        receipt
            .after
            .starts_with(r#"{"kind": "steelgum.test-lighting", "version": 2,"#),
        "{}",
        receipt.after
    );
}

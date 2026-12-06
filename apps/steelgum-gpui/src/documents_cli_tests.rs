use std::ffi::OsString;
use std::path::Path;

use anyhow::Result;
use serde_json::json;

use super::edit;

const MANIFEST: &str = r#"{
  "kind": "steelgum.project",
  "version": 2,
  "uuid": "01900000-0000-7000-8000-000000000000",
  "name": "Test",
  "scene": "2b07fb6b-87fe-5113-a764-17fb82174732",
  "runner": null,
  "assets": null
}
"#;

const PREVIEW: &str = "assets/door.preview.json";

fn arguments(root: &Path, extra: &[&str]) -> Vec<OsString> {
    ["--project", root.to_str().unwrap_or_default()]
        .iter()
        .chain(extra)
        .map(OsString::from)
        .collect()
}

fn parts(height: f32) -> serde_json::Value {
    json!([{"positions": [[0, height, 0], [1, height, 0], [0, height + 1., 0]],
        "normals": [[0, 0, 1], [0, 0, 1], [0, 0, 1]],
        "colors": [[1, 1, 1, 1], [1, 1, 1, 1], [1, 1, 1, 1]],
        "indices": [0, 1, 2], "roughness": 0.5}])
}

#[test]
fn creates_then_replaces_a_preview_model_keeping_its_uuid() -> Result<()> {
    let folder = tempfile::tempdir()?;
    let root = folder.path().canonicalize()?;
    std::fs::write(root.join("steelgum.json"), MANIFEST)?;
    let create = root.join("create.json");
    std::fs::write(
        &create,
        json!([{"op": "add", "path": "/parts", "value": parts(0.)}]).to_string(),
    )?;
    let created: serde_json::Value = serde_json::from_str(&edit(&arguments(
        &root,
        &["--json", PREVIEW, create.to_str().unwrap_or_default()],
    ))?)?;
    assert_eq!(created["created"], true);
    assert_eq!(created["identity"][0]["action"], "minted");
    let uuid = created["identity"][0]["uuid"].clone();
    let sha = created["sha256"].as_str().unwrap_or_default().to_owned();

    let replace = root.join("replace.json");
    std::fs::write(
        &replace,
        json!([{"op": "replace", "path": "/parts", "value": parts(2.)}]).to_string(),
    )?;
    let replace = replace.to_str().unwrap_or_default();
    let report = edit(&arguments(&root, &["--sha256", &sha, PREVIEW, replace]))?;
    assert!(
        report.starts_with("Edited assets/door.preview.json"),
        "{report}"
    );
    let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(PREVIEW))?)?;
    assert_eq!(stored["uuid"], uuid);
    assert_eq!(stored["parts"][0]["positions"][0], json!([0, 2.0, 0]));

    let stale = edit(&arguments(&root, &["--sha256", &sha, PREVIEW, replace])).unwrap_err();
    let message = format!("{stale:#}");
    assert!(message.contains("changed since it was read"), "{message}");
    assert!(
        edit(&arguments(&root, &[PREVIEW])).is_err(),
        "a patch is required"
    );
    Ok(())
}

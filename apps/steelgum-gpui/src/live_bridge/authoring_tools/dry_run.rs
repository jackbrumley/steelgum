//! Dry runs of scene batches and document edits: every check, no write.
//!
//! A dry run never goes through the open window, because nothing changes
//! and so nothing enters its Undo history.

use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use steelgum::documents;
use steelgum::json_patch::PatchOp;
use steelgum::scene_links::read_scene;
use steelgum::scene_ops::{SceneOp, plan_scene_ops};

use super::scene_ops_reply;
use crate::editor::scene_sha256;

/// The largest planned document text a dry run returns inline.
const MAX_TEXT_BYTES: usize = 64 * 1024;

/// Check a scene batch and return what it would change.
pub(super) fn plan_scene(
    root: &Path,
    scene: &Path,
    expected_sha256: &str,
    ops: Value,
) -> Result<Value> {
    let parsed: Vec<SceneOp> = serde_json::from_value(ops).context("Invalid scene operations")?;
    let file = read_scene(root, scene)?;
    ensure!(
        scene_sha256(&file.text) == expected_sha256,
        "{} changed since it was read. Call steelgum_scene again and retry with its working_sha256.",
        scene.display()
    );
    let receipt = plan_scene_ops(root, scene, &file.text, &parsed)?;
    let mut reply = scene_ops_reply(scene, &receipt, false)?;
    // The objects and groups as they are now, beside `objects` and `groups` as they would be.
    let before = file.scene;
    let touched = || receipt.changed.iter().chain(&receipt.deleted);
    reply["before"] = json!({
        "objects": touched().filter_map(|id| before.object(id)).collect::<Vec<_>>(),
        "groups": touched().filter_map(|id| before.group(id)).collect::<Vec<_>>(),
    });
    mark_planned(&mut reply, "working_sha256", json!(expected_sha256));
    Ok(reply)
}

/// Check a document patch and return the changed values and the new text.
pub(super) fn plan_document(
    root: &Path,
    document: &str,
    expected_sha256: Option<&str>,
    initial: Option<&Value>,
    patch: &[PatchOp],
) -> Result<Value> {
    let receipt = documents::plan(root, document, expected_sha256, initial, patch)?;
    let mut reply = serde_json::to_value(&receipt)?;
    // A real edit mints its own UUIDs, so these only show where they go.
    if let Some(changes) = reply["identity"].as_array_mut() {
        for change in changes
            .iter_mut()
            .filter(|change| change["action"] == "minted")
        {
            change["provisional"] = json!(true);
        }
    }
    if receipt.after.len() <= MAX_TEXT_BYTES {
        reply["text"] = json!(receipt.after);
    } else {
        reply["text_omitted"] = json!(format!(
            "The planned text is {} bytes; `changes` lists every written value",
            receipt.after.len()
        ));
    }
    mark_planned(&mut reply, "sha256", json!(expected_sha256));
    Ok(reply)
}

/// Report the fingerprint the file would get as `planned_sha256`, and keep
/// `field` at the fingerprint on disk, which a real edit still needs.
fn mark_planned(reply: &mut Value, field: &str, current: Value) {
    reply["planned_sha256"] = reply[field].take();
    reply[field] = current;
    reply["dry_run"] = json!(true);
    reply["applied"] = json!(false);
    if let Some(reply) = reply.as_object_mut() {
        reply.remove("undo");
        reply.remove("through_window");
    }
}

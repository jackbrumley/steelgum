//! Writing a preview model file from its parts: [`save_preview_model`].
//!
//! It creates the file with a minted UUID or replaces the geometry of the
//! revision the caller read, keeping the UUID, through the same checked
//! document edit as `steelgum_edit_document`. Saving the parts the file
//! already holds writes nothing.

use std::path::Path;

use serde_json::Value;

use crate::documents::{self, DocumentError, DocumentReceipt};
use crate::identity::Uuid;
use crate::json_patch::PatchOp;

use super::{MAX_MODEL_BYTES, MeshPart, PreviewModel};
use crate::kinds::EngineKind;

/// Create the preview model file `document`, a project-relative path its
/// name patterns match such as `assets/door.preview.json`, from `parts`, or
/// replace the parts of the revision with `expected_sha256`.
///
/// A new file gets its header and a minted UUIDv7; a replaced file keeps
/// its UUID. The whole document is checked as `steelgum.preview-model`
/// and must fit the 4 MiB [`StaticModel::read`] accepts. It is written
/// only if the file is still absent, or still the revision the caller read.
/// When that revision already holds `parts`, nothing is written and the
/// result is [`PreviewModelSave::Unchanged`], so a rebake is repeatable.
pub fn save_preview_model(
    root: &Path,
    document: &str,
    parts: &[MeshPart],
    expected_sha256: Option<&str>,
) -> Result<PreviewModelSave, DocumentError> {
    if documents::resolve(root, document)?.kind_id() != Some(PreviewModel::ID.as_str()) {
        return Err(DocumentError::Invalid(format!(
            "{document} is not a preview model file. Name it NAME.preview.json, or put it in a previews folder"
        )));
    }
    let parts = parts_value(parts)?;
    if let Some(expected) = expected_sha256 {
        let current = documents::read(root, document)?;
        // A stale revision falls through to the edit, which refuses it.
        if current.sha256 == expected && stored_parts(&current)? == parts {
            let uuid = file_uuid(
                document,
                &current.node.to_value().map_err(|error| {
                    DocumentError::Invalid(format!(
                        "could not read {document}: {}",
                        steelgum_platform::error_chain::ErrorChain(&error)
                    ))
                })?,
            )?;
            return Ok(PreviewModelSave::Unchanged {
                sha256: current.sha256,
                uuid,
            });
        }
    }
    let path = "/parts".to_owned();
    let operation = match expected_sha256 {
        Some(_) => PatchOp::Replace { path, value: parts },
        None => PatchOp::Add { path, value: parts },
    };
    let receipt = documents::plan(root, document, expected_sha256, None, &[operation])?;
    if receipt.after.len() as u64 > MAX_MODEL_BYTES {
        return Err(DocumentError::Invalid(format!(
            "{document} would be {} bytes, over the 4 MiB a preview model may hold. Split the geometry across several files or simplify it",
            receipt.after.len()
        )));
    }
    documents::commit(root, &receipt)?;
    let after = crate::json_text::parse_value(receipt.after.as_bytes()).map_err(|error| {
        DocumentError::Invalid(format!(
            "could not read the written {document}: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })?;
    let uuid = file_uuid(document, &after)?;
    Ok(PreviewModelSave::Written {
        receipt: Box::new(receipt),
        uuid,
    })
}

/// What [`save_preview_model`] did.
#[derive(Debug)]
pub enum PreviewModelSave {
    /// The file was created, or its parts replaced.
    Written {
        receipt: Box<DocumentReceipt>,
        uuid: Uuid,
    },
    /// The revision the caller read already held these parts; nothing was
    /// written.
    Unchanged { sha256: String, uuid: Uuid },
}

impl PreviewModelSave {
    /// The preview model file's own UUID.
    pub fn uuid(&self) -> Uuid {
        match self {
            Self::Written { uuid, .. } | Self::Unchanged { uuid, .. } => *uuid,
        }
    }

    /// The fingerprint of the file as it now stands.
    pub fn sha256(&self) -> &str {
        match self {
            Self::Written { receipt, .. } => &receipt.sha256,
            Self::Unchanged { sha256, .. } => sha256,
        }
    }
}

/// `parts` as the JSON value a preview model stores. Stored floats are read
/// back into `f32` before comparing, so equal geometry compares equal.
fn parts_value(parts: &[MeshPart]) -> Result<Value, DocumentError> {
    serde_json::to_value(parts).map_err(|error| {
        DocumentError::Invalid(format!(
            "could not write the preview model's parts: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })
}

fn stored_parts(current: &documents::DocumentRead) -> Result<Value, DocumentError> {
    let invalid = |error: &(dyn std::error::Error + 'static)| {
        DocumentError::Invalid(format!(
            "could not read the parts of {}: {}",
            current.document,
            steelgum_platform::error_chain::ErrorChain(error)
        ))
    };
    let value = current.node.to_value().map_err(|error| invalid(&error))?;
    let parts: Vec<MeshPart> =
        serde_json::from_value(value["parts"].clone()).map_err(|error| invalid(&error))?;
    parts_value(&parts)
}

fn file_uuid(document: &str, value: &Value) -> Result<Uuid, DocumentError> {
    let text = value["uuid"]
        .as_str()
        .ok_or_else(|| DocumentError::Invalid(format!("{document} has no file uuid")))?;
    Uuid::parse(text).map_err(|error| {
        DocumentError::Invalid(format!(
            "{document} has an invalid file uuid: {}",
            steelgum_platform::error_chain::ErrorChain(&error)
        ))
    })
}

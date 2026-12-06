//! Where an edit starts: the revision the caller read, checked against its
//! fingerprint, or a new document's starting content and header.

use serde_json::Value;

use crate::json_text::Node;
use crate::kinds::{self, KindRegistry};

use super::{Document, DocumentError, DocumentKind, fingerprint};

/// The text and tree a patch applies to: the current revision, or a new
/// document's starting content.
pub(super) fn starting_point(
    kinds: &KindRegistry,
    document: &Document,
    expected_sha256: Option<&str>,
    current: Option<&str>,
    initial: Option<&Value>,
) -> Result<(String, Node), DocumentError> {
    let path = &document.path;
    match (expected_sha256, current) {
        (Some(_), None) => Err(DocumentError::Missing { path: path.clone() }),
        (None, Some(_)) => Err(DocumentError::Exists { path: path.clone() }),
        (Some(expected), Some(text)) => {
            if fingerprint(text) != expected {
                return Err(DocumentError::Stale { path: path.clone() });
            }
            let node = Node::parse(text).map_err(|source| DocumentError::Json {
                path: path.clone(),
                source,
            })?;
            Ok((text.to_owned(), node))
        }
        (None, None) => {
            if document.kind == DocumentKind::Manifest {
                return Err(DocumentError::Invalid(
                    "steelgum.json cannot be created through a document edit".into(),
                ));
            }
            // A registered kind starts with its header at the current
            // version, so a patch only adds content.
            let version = document.kind_id().and_then(|id| kinds.get(id)).map(|kind| {
                let mut header = Vec::new();
                if kind.unheaded().is_headed(kind.version()) {
                    header.push((
                        kinds::header::KIND_FIELD.into(),
                        Node::String(kind.id().to_owned()),
                    ));
                }
                header.push((
                    kinds::header::VERSION_FIELD.into(),
                    Node::Number(kind.version().to_string()),
                ));
                Node::Object(header)
            });
            let start = match initial {
                Some(initial) => Node::from_value(initial),
                None => version.unwrap_or(Node::Object(Vec::new())),
            };
            Ok((format!("{}\n", start.to_pretty()), start))
        }
    }
}

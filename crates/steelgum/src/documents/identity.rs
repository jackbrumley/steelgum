//! Record identity in a document edit: new records get a minted UUID,
//! labels written into reference fields become the UUIDs they name, and an
//! edit that changes a UUID, the `kind` or the `version` is refused.
//!
//! The document's schemas say where its records and references are, through
//! [`unsettled_sites`]: the identity walker behind `Kind::identity_sites`,
//! for a document whose labels and new records are not settled yet. A game
//! data document's own schema may mark records and references too. A label in a reference
//! field resolves among the patched document's own records when its schema
//! defines records of that kind, so one patch can add a record and refer to
//! it; otherwise it resolves through the project index. A project file is
//! named by its path and resolves through its `.uid` sidecar.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use super::{Document, DocumentError, DocumentKind};
use crate::identity::index::{ProjectIndex, kind_identity};
use crate::identity::{Lookup, Uuid, files};
use crate::json_patch;
use crate::json_schema::identity::{IdentitySite, SiteRole, defines_records, unsettled_sites};
use crate::json_text::Node;
use crate::kinds::header::{KIND_FIELD, VERSION_FIELD};
use crate::kinds::{EngineKind, FILE_UUID_FIELD, Kind, KindRegistry};
use crate::playtest::RouteInfo;
use crate::references::IdKind;
use steelgum_platform::error_chain::ErrorChain;

/// The member of a record that holds its label.
const LABEL_FIELD: &str = "id";
/// The member of a record that holds its UUID.
const UUID_FIELD: &str = "uuid";

/// What an edit did for one record or reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityAction {
    /// A new record got a new UUIDv7.
    Minted,
    /// A label in a reference field became the UUID of the record it names.
    Resolved,
}

/// One record given a UUID, or one reference resolved, by an edit.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct IdentityChange {
    /// The record object, or the reference value or key.
    pointer: String,
    action: IdentityAction,
    kind: IdKind,
    /// The record's label.
    id: String,
    uuid: Uuid,
}

impl IdentityChange {
    /// What the record or file is, such as a preview model.
    pub fn kind(&self) -> IdKind {
        self.kind
    }

    pub fn action(&self) -> IdentityAction {
        self.action
    }

    pub fn uuid(&self) -> Uuid {
        self.uuid
    }

    pub fn id(&self) -> &str {
        &self.id
    }
}

/// The document an edit settles, and what it is checked against.
pub(super) struct Edited<'a> {
    pub root: &'a Path,
    pub path: &'a Path,
    /// The schemas of the document's registered kinds.
    pub schemas: &'a [Value],
    /// Whether the document is of a registered kind, whose `kind` and
    /// `version` only the upgrade command writes.
    pub headed: bool,
    /// The document before the patch, or `None` when the edit creates it.
    pub before: Option<&'a Value>,
    /// What the file's own UUID names, for a kind that stores it at the
    /// top level, which a create mints and an edit never changes.
    pub file_uuid: Option<IdKind>,
}

/// One record in a document: its kind, label and UUID.
struct Found {
    pointer: String,
    kind: IdKind,
    label: String,
    uuid: Option<Uuid>,
}

impl Edited<'_> {
    /// Mint UUIDs for new records and resolve labels in reference fields
    /// in `node`, the patched document, after refusing any change to a
    /// UUID, the `kind` or the `version`.
    pub(super) fn settle(&self, node: &mut Node) -> Result<Vec<IdentityChange>, DocumentError> {
        let after = self.value(node)?;
        self.check_header(&after)?;
        let mut changes: Vec<IdentityChange> =
            self.settle_file_uuid(node, &after)?.into_iter().collect();
        let before = match self.before {
            Some(before) => self.records(before)?,
            None => Vec::new(),
        };
        let found = self.records(&after)?;
        self.check_kept(&before, &found)?;
        let mut labels: HashMap<(IdKind, String), Uuid> = HashMap::new();
        for record in found {
            let uuid = match record.uuid {
                Some(uuid) => uuid,
                None => {
                    let uuid = Uuid::mint();
                    insert_uuid(node, &record.pointer, uuid).map_err(|problem| {
                        self.invalid(&record.pointer, format!("cannot add its uuid: {problem}"))
                    })?;
                    changes.push(IdentityChange {
                        pointer: record.pointer.clone(),
                        action: IdentityAction::Minted,
                        kind: record.kind,
                        id: record.label.clone(),
                        uuid,
                    });
                    uuid
                }
            };
            labels.insert((record.kind, record.label), uuid);
        }
        let references = self
            .sites(&after)
            .into_iter()
            .filter(|site| site.role != SiteRole::Record);
        let mut index = Lazy::new(self.root);
        for site in references {
            if let Some(change) = self.resolve(node, &site, &labels, &mut index)? {
                changes.push(change);
            }
        }
        Ok(changes)
    }

    fn value(&self, node: &Node) -> Result<Value, DocumentError> {
        node.to_value().map_err(|source| DocumentError::Json {
            path: self.path.to_owned(),
            source,
        })
    }

    fn invalid(&self, pointer: &str, problem: String) -> DocumentError {
        DocumentError::Invalid(format!("{} {pointer}: {problem}", self.path.display()))
    }

    /// Only the upgrade command writes a registered document's header.
    fn check_header(&self, after: &Value) -> Result<(), DocumentError> {
        let Some(before) = self.before.filter(|_| self.headed) else {
            return Ok(());
        };
        for field in [KIND_FIELD, VERSION_FIELD] {
            if before.get(field) != after.get(field) {
                return Err(self.invalid(
                    &format!("/{field}"),
                    format!(
                        "an edit cannot change {field:?}. Only {} writes a new version",
                        crate::kinds::UPGRADE_COMMAND
                    ),
                ));
            }
        }
        Ok(())
    }

    /// The file's own UUID, for a kind that stores one: a new file gets a
    /// minted UUIDv7 after its header and must not bring one, and an edit
    /// keeps the UUID the file had.
    fn settle_file_uuid(
        &self,
        node: &mut Node,
        after: &Value,
    ) -> Result<Option<IdentityChange>, DocumentError> {
        let Some(file_kind) = self.file_uuid else {
            return Ok(None);
        };
        let at = format!("/{FILE_UUID_FIELD}");
        let stored = after.get(FILE_UUID_FIELD);
        let Some(before) = self.before else {
            if let Some(brought) = stored {
                return Err(self.invalid(&at, format!(
                    "a new file brings its own uuid {brought}. Omit it: the tool mints the file's UUID"
                )));
            }
            let uuid = Uuid::mint();
            insert_file_uuid(node, uuid).map_err(|problem| {
                self.invalid(&at, format!("cannot add the file's uuid: {problem}"))
            })?;
            return Ok(Some(IdentityChange {
                pointer: String::new(),
                action: IdentityAction::Minted,
                kind: file_kind,
                id: self.path.to_string_lossy().replace('\\', "/"),
                uuid,
            }));
        };
        let kept = before.get(FILE_UUID_FIELD);
        if kept != stored {
            let kept = kept.map_or_else(|| "none".to_owned(), Value::to_string);
            let stored = stored.map_or_else(|| "none".to_owned(), Value::to_string);
            return Err(self.invalid(&at, format!(
                "the edit changes the file's uuid from {kept} to {stored}. A file's UUID never changes; leave {FILE_UUID_FIELD:?} out of the patch"
            )));
        }
        Ok(None)
    }

    /// Every identity site any of the document's schemas marks, once.
    fn sites(&self, value: &Value) -> Vec<IdentitySite> {
        let mut found: Vec<IdentitySite> = Vec::new();
        for schema in self.schemas {
            for site in unsettled_sites(schema, value) {
                if !found.contains(&site) {
                    found.push(site);
                }
            }
        }
        found
    }

    /// Every record in `value` with its label and stored UUID.
    fn records(&self, value: &Value) -> Result<Vec<Found>, DocumentError> {
        let mut found = Vec::new();
        for site in self.sites(value) {
            if site.role != SiteRole::Record {
                continue;
            }
            let Some(record) = value.pointer(&site.pointer).and_then(Value::as_object) else {
                continue;
            };
            // A record without a text label fails the schema check later,
            // which names the field.
            let Some(label) = record.get(LABEL_FIELD).and_then(Value::as_str) else {
                continue;
            };
            let uuid = match record.get(UUID_FIELD) {
                None => None,
                Some(Value::String(text)) => Some(Uuid::parse(text).map_err(|error| {
                    self.invalid(
                        &format!("{}/{UUID_FIELD}", site.pointer),
                        ErrorChain(&error).to_string(),
                    )
                })?),
                Some(other) => {
                    return Err(self.invalid(
                        &format!("{}/{UUID_FIELD}", site.pointer),
                        format!("a uuid is a string, not {other}"),
                    ));
                }
            };
            found.push(Found {
                pointer: site.pointer,
                kind: site.kind,
                label: label.to_owned(),
                uuid,
            });
        }
        Ok(found)
    }

    /// A record keeps its UUID: a record that keeps its label keeps its
    /// UUID, a new record brings none, and no two records share one.
    fn check_kept(&self, before: &[Found], after: &[Found]) -> Result<(), DocumentError> {
        let old: HashMap<(IdKind, &str), Option<Uuid>> = before
            .iter()
            .map(|record| ((record.kind, record.label.as_str()), record.uuid))
            .collect();
        let existing: HashSet<Uuid> = before.iter().filter_map(|record| record.uuid).collect();
        let mut seen: HashSet<Uuid> = HashSet::new();
        for record in after {
            let kept = old
                .get(&(record.kind, record.label.as_str()))
                .copied()
                .flatten();
            let at = format!("{}/{UUID_FIELD}", record.pointer);
            let label = &record.label;
            match (kept, record.uuid) {
                (Some(kept), Some(uuid)) if kept != uuid => {
                    return Err(self.invalid(&at, format!(
                        "the edit changes the UUID of {label:?} from {kept} to {uuid}. A UUID never changes"
                    )));
                }
                (Some(kept), None) => {
                    return Err(self.invalid(&at, format!(
                        "{label:?} named the record {kept} before this edit, and the edit leaves it without its uuid, which would make a new record under that label. Keep \"uuid\": \"{kept}\" in the record, or change its fields with replace or merge"
                    )));
                }
                (None, Some(uuid)) if !existing.contains(&uuid) => {
                    return Err(self.invalid(&at, format!(
                        "the new record {label:?} brings its own uuid {uuid}. Omit it: the tool mints a UUID for every new record"
                    )));
                }
                _ => {}
            }
            if let Some(uuid) = record.uuid
                && !seen.insert(uuid)
            {
                return Err(self.invalid(&at, format!(
                    "{label:?} has the uuid {uuid}, which another record in the document has. A copy is a new record: remove its uuid and the tool mints one"
                )));
            }
        }
        Ok(())
    }

    /// Resolve one reference that holds a label to the UUID it names.
    fn resolve(
        &self,
        node: &mut Node,
        site: &IdentitySite,
        labels: &HashMap<(IdKind, String), Uuid>,
        index: &mut Lazy<'_>,
    ) -> Result<Option<IdentityChange>, DocumentError> {
        let text = match site.role {
            SiteRole::ReferenceKey => key_of(&site.pointer),
            _ => match node.pointer(&site.pointer) {
                Some(Node::String(text)) => text.clone(),
                _ => return Ok(None),
            },
        };
        let lookup = Lookup::parse(&text)
            .map_err(|error| self.invalid(&site.pointer, ErrorChain(&error).to_string()))?;
        let Lookup::Label(label) = lookup else {
            return Ok(None);
        };
        let uuid = self.label_uuid(site, &label, labels, index)?;
        let written = match site.role {
            SiteRole::ReferenceKey => rename_key(node, &site.pointer, &uuid.to_string()),
            _ => json_patch::value_mut(node, &site.pointer)
                .map(|value| *value = Node::String(uuid.to_string())),
        };
        written.map_err(|problem| self.invalid(&site.pointer, problem))?;
        Ok(Some(IdentityChange {
            pointer: site.pointer.clone(),
            action: IdentityAction::Resolved,
            kind: site.kind,
            id: label,
            uuid,
        }))
    }

    /// The UUID of the record of the site's kind that `label` names.
    fn label_uuid(
        &self,
        site: &IdentitySite,
        label: &str,
        labels: &HashMap<(IdKind, String), Uuid>,
        index: &mut Lazy<'_>,
    ) -> Result<Uuid, DocumentError> {
        let noun = kind_identity(site.kind).noun;
        if self
            .schemas
            .iter()
            .any(|schema| defines_records(schema, site.kind))
        {
            return labels
                .get(&(site.kind, label.to_owned()))
                .copied()
                .ok_or_else(|| {
                    self.invalid(&site.pointer, format!(
                        "no {noun} in this document is labelled {label:?}. Give a label the document defines, or a UUID"
                    ))
                });
        }
        if site.kind == IdKind::Asset {
            return match files::read(self.root, Path::new(label)) {
                Ok(Some(uuid)) => Ok(uuid),
                Ok(None) => Err(self.invalid(&site.pointer, format!(
                    "the project file {label:?} has no .uid sidecar, so it has no UUID yet. Run steelgum --adopt-files on its folder first"
                ))),
                Err(error) => Err(self.invalid(&site.pointer, ErrorChain(&error).to_string())),
            };
        }
        let record = index
            .get(self)?
            .resolve(&Lookup::Label(label.to_owned()), site.kind, None)
            .map_err(|error| self.invalid(&site.pointer, ErrorChain(&error).to_string()))?;
        record.uuid.ok_or_else(|| {
            self.invalid(
                &site.pointer,
                format!(
                    "the {noun} {label:?} in {} has no UUID yet. Run steelgum --upgrade-project",
                    record.file.display()
                ),
            )
        })
    }
}

/// Mint, resolve and check record identity in the patched `node`, with
/// the schema of the document's registered kind.
pub(super) fn settle(
    kinds: &KindRegistry,
    root: &Path,
    document: &Document,
    exists: bool,
    original: &Node,
    node: &mut Node,
) -> Result<Vec<IdentityChange>, DocumentError> {
    let engine = engine_kind(kinds, document);
    let declared = document.kind_id().and_then(|id| kinds.get(id));
    let mut schemas: Vec<Value> = [engine, declared]
        .into_iter()
        .flatten()
        .map(|kind| kind.schema().clone())
        .collect();
    schemas.dedup();
    let before = match exists {
        true => Some(original.to_value().map_err(|source| DocumentError::Json {
            path: document.path.clone(),
            source,
        })?),
        false => None,
    };
    Edited {
        root,
        path: &document.path,
        schemas: &schemas,
        headed: engine.or(declared).is_some(),
        before: before.as_ref(),
        file_uuid: engine
            .or(declared)
            .filter(|kind| kind.carries_file_uuid())
            .map(file_id_kind),
    }
    .settle(node)
}

/// What a minted file UUID names in the identity report: a preview model
/// or a scene by its own kind, any other file as an asset.
fn file_id_kind(kind: &Kind) -> IdKind {
    let id = kind.id();
    if id == crate::rendering::model::PreviewModel::ID.as_str() {
        IdKind::PreviewModel
    } else if id == crate::SceneDocument::ID.as_str() {
        IdKind::Scene
    } else {
        IdKind::Asset
    }
}

/// The engine kind a document is by its place: the manifest's by its fixed
/// path, a playtest route's by its folder, a registered document's by its
/// path. A data document's kind is the one it declares.
fn engine_kind<'a>(kinds: &'a KindRegistry, document: &Document) -> Option<&'a Kind> {
    match &document.kind {
        DocumentKind::Manifest => kinds.fixed(&document.path),
        DocumentKind::Playtest => kinds.get(<RouteInfo as EngineKind>::ID.as_str()),
        DocumentKind::Registered(id) => kinds.get(id),
        DocumentKind::Data(_) => None,
    }
}

/// The project index, loaded the first time a label needs it.
struct Lazy<'a> {
    root: &'a Path,
    index: Option<ProjectIndex>,
}

impl<'a> Lazy<'a> {
    fn new(root: &'a Path) -> Self {
        Self { root, index: None }
    }

    fn get(&mut self, edited: &Edited<'_>) -> Result<&ProjectIndex, DocumentError> {
        if self.index.is_none() {
            let loaded = ProjectIndex::load(self.root).map_err(|error| {
                DocumentError::Invalid(format!(
                    "{}: could not index the project to resolve labels: {}",
                    edited.path.display(),
                    ErrorChain(&error)
                ))
            })?;
            self.index = Some(loaded);
        }
        self.index
            .as_ref()
            .ok_or_else(|| DocumentError::Invalid("the project index was not loaded".into()))
    }
}

/// Put `uuid` into the record at `pointer`, directly after its label.
fn insert_uuid(node: &mut Node, pointer: &str, uuid: Uuid) -> Result<(), String> {
    let Node::Object(members) = json_patch::value_mut(node, pointer)? else {
        return Err("the record is not an object".into());
    };
    let at = members
        .iter()
        .position(|(name, _)| name == LABEL_FIELD)
        .map_or(0, |label| label + 1);
    members.insert(at, (UUID_FIELD.to_owned(), Node::String(uuid.to_string())));
    Ok(())
}

/// Put the file's `uuid` into the document, directly after its header.
fn insert_file_uuid(node: &mut Node, uuid: Uuid) -> Result<(), String> {
    let Node::Object(members) = node else {
        return Err("the document is not an object".into());
    };
    let at = members
        .iter()
        .rposition(|(name, _)| name == KIND_FIELD || name == VERSION_FIELD)
        .map_or(0, |header| header + 1);
    members.insert(
        at,
        (FILE_UUID_FIELD.to_owned(), Node::String(uuid.to_string())),
    );
    Ok(())
}

/// The last token of a pointer, unescaped: a map key.
fn key_of(pointer: &str) -> String {
    let last = pointer.rsplit_once('/').map_or(pointer, |(_, last)| last);
    last.replace("~1", "/").replace("~0", "~")
}

/// Rename the map key at `pointer` in place, keeping its position.
fn rename_key(node: &mut Node, pointer: &str, key: &str) -> Result<(), String> {
    let (parent, _) = pointer
        .rsplit_once('/')
        .ok_or_else(|| format!("{pointer:?} names no map key"))?;
    let old = key_of(pointer);
    let Node::Object(members) = json_patch::value_mut(node, parent)? else {
        return Err(format!("{parent} is not an object"));
    };
    if members.iter().any(|(name, _)| name == key) {
        return Err(format!("the map already has the key {key}"));
    }
    let entry = members
        .iter_mut()
        .find(|(name, _)| *name == old)
        .ok_or_else(|| format!("no key {old:?}"))?;
    entry.0 = key.to_owned();
    Ok(())
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod tests;

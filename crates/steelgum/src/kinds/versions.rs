//! A registered kind's versions: reading the stored version, refusing an
//! older or newer document, the migration steps that raise one, and the
//! text of an upgraded document.

use serde_json::{Value, json};
use steelgum_platform::error_chain::ErrorChain;

use super::header::{self, HeaderError};
use super::{
    Kind, KindContext, KindError, MigrationContext, Origin, Scope, UPGRADE_COMMAND, Upgraded,
};

impl Kind {
    /// The version a document of this kind stores, read from its header.
    pub fn stored_version(&self, value: &Value) -> Result<u32, KindError> {
        header::stored_version(&self.id, self.unheaded, value).map_err(|error| self.header(&error))
    }

    /// Accept only a document at the current version. An older authored
    /// document names the upgrade command; Steelgum never upgrades it in
    /// memory. An exchange document of any other version, or without the
    /// header, came from another Steelgum build, and the error says so.
    pub fn require_current(&self, value: &Value) -> Result<(), KindError> {
        let mismatch = |error: HeaderError| Err(self.header(&error));
        let stored = match header::stored_version(&self.id, self.unheaded, value) {
            Ok(stored) => stored,
            // Exchange kinds are headed from version 1, so a file without
            // `kind` predates the kind, whatever `version` it stores.
            Err(HeaderError::MissingKind) if self.scope == Scope::Exchange => {
                return mismatch(HeaderError::OtherBuild {
                    kind: self.id.clone(),
                    found: None,
                    current: self.version,
                });
            }
            Err(error) => return mismatch(error),
        };
        match stored.cmp(&self.version) {
            std::cmp::Ordering::Equal => Ok(()),
            _ if self.scope == Scope::Exchange => mismatch(HeaderError::OtherBuild {
                kind: self.id.clone(),
                found: Some(stored),
                current: self.version,
            }),
            std::cmp::Ordering::Greater => mismatch(HeaderError::Newer {
                kind: self.id.clone(),
                version: stored,
                current: self.version,
            }),
            std::cmp::Ordering::Less => mismatch(HeaderError::Older {
                kind: self.id.clone(),
                version: stored,
                current: self.version,
            }),
        }
    }

    /// Raise a document to the current version through every migration
    /// step, without checking the result. Only the project upgrade, the
    /// migration fixture checks and [`Kind::upgrade_per_user`] call it.
    pub fn upgrade(
        &self,
        mut value: Value,
        context: &MigrationContext<'_>,
    ) -> Result<Upgraded, KindError> {
        let stored = self.stored_version(&value)?;
        if stored > self.version {
            return Err(self.header(&HeaderError::Newer {
                kind: self.id.clone(),
                version: stored,
                current: self.version,
            }));
        }
        for from in stored..self.version {
            value = self.step(value, from, context)?;
        }
        Ok(Upgraded {
            value,
            migrated_from: (stored < self.version).then_some(stored),
        })
    }

    /// Apply the one migration step from version `from` to `from + 1`, then
    /// write the new header. The migration fixture checks run steps one at
    /// a time.
    pub fn step(
        &self,
        mut value: Value,
        from: u32,
        context: &MigrationContext<'_>,
    ) -> Result<Value, KindError> {
        let step = self
            .migrations
            .iter()
            .find(|migration| migration.from == from)
            .ok_or_else(|| {
                self.problem(
                    "/version",
                    format!("Steelgum cannot upgrade version {from} documents"),
                )
            })?;
        (step.upgrade)(&mut value, context).map_err(|message| {
            self.problem(
                "",
                format!("upgrading version {from} to {}: {message}", from + 1),
            )
        })?;
        let object = value.as_object_mut().ok_or_else(|| {
            self.problem("", format!("upgrading version {from} left no JSON object"))
        })?;
        if self.unheaded.is_headed(from + 1) {
            object.insert(header::KIND_FIELD.into(), json!(self.id));
        }
        object.insert(header::VERSION_FIELD.into(), json!(from + 1));
        Ok(value)
    }

    /// The text of an upgraded document: `original` with only what the
    /// migration changed rewritten, so a reviewer's diff shows only that.
    /// New members land where the kind's type writes them, `kind` and
    /// `version` first; fields the type does not list keep their place.
    pub fn write_text(&self, original: &str, upgraded: &Value) -> Result<String, KindError> {
        use crate::json_text::{Node, Numbers, rewrite};
        let order = (self.order)(upgraded).map_err(|message| {
            self.problem(
                "",
                format!("the upgraded document does not fit its type: {message}"),
            )
        })?;
        let node = Node::ordered_like(upgraded, &order);
        rewrite(original, &node, Numbers::Exact)
            .map_err(|error| self.problem("", ErrorChain(&error).to_string()))
    }

    /// Load a per-user document, upgrading an older version. The caller
    /// writes an upgraded document back at once and reports the upgrade.
    /// `project` is the UUID of the project whose records the file names,
    /// such as the game whose input actions a player rebound, or `None` for
    /// a file that names no project records.
    pub fn upgrade_per_user(
        &self,
        value: Value,
        context: &KindContext<'_>,
        project: Option<crate::identity::Uuid>,
    ) -> Result<Upgraded, KindError> {
        if self.scope != Scope::PerUser {
            return Err(self.problem(
                "/version",
                format!(
                    "{} is authored project data, which only `{UPGRADE_COMMAND}` upgrades",
                    self.id
                ),
            ));
        }
        let migration = match project {
            Some(project) => MigrationContext::in_project(context.document, project),
            None => context.migration(),
        };
        let upgraded = self.upgrade(value, &migration)?;
        Ok(Upgraded {
            value: self.check_current(upgraded.value, context)?,
            migrated_from: upgraded.migrated_from,
        })
    }

    pub(super) fn header(&self, error: &HeaderError) -> KindError {
        // A game kind never shipped without its header, so no upgrade adds
        // one: the fix is to write it.
        let missing = matches!(
            error,
            HeaderError::MissingKind | HeaderError::MissingVersion
        );
        let problem = match self.origin {
            Origin::Game if missing => HeaderError::MissingHeader {
                kind: self.id.clone(),
                version: self.version,
            }
            .problem(),
            Origin::Engine | Origin::Game => error.problem(),
        };
        KindError {
            kind: self.id.clone(),
            problems: vec![problem],
        }
    }
}

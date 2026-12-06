//! Migration steps and what they may consult: the document's path and the
//! project UUID every derived record UUID needs.

use std::path::Path;

use serde_json::Value;

use crate::identity::Uuid;

/// One migration step: it rewrites a document of version `from` into the
/// shape of version `from + 1`. The registry then sets `version` itself,
/// and `kind` when version `from + 1` stores the full header.
#[derive(Clone, Copy)]
pub struct Migration {
    pub from: u32,
    pub upgrade: fn(&mut Value, &MigrationContext<'_>) -> Result<(), String>,
}

/// What a migration step may consult besides the document.
///
/// The project UUID lets a step derive the same record UUIDs as the rest of
/// the project. The identity migration in `docs/data-formats.md` (step F6)
/// adds the index of the labels records had before it.
#[derive(Clone, Copy, Debug)]
pub struct MigrationContext<'a> {
    /// The document's project-relative path: the scope of its records' labels.
    pub document: &'a Path,
    /// The project's UUID from `steelgum.json`, the namespace of every UUID
    /// a step derives. `None` for per-user files, which belong to no project.
    /// Private so that every step reads it through [`Self::project`], which
    /// refuses a missing one.
    project: Option<Uuid>,
}

impl<'a> MigrationContext<'a> {
    /// The context of a document in the project with this UUID.
    pub fn in_project(document: &'a Path, project: Uuid) -> Self {
        Self {
            document,
            project: Some(project),
        }
    }

    /// The context of a document that belongs to no project, such as a
    /// per-user file. Steps that derive UUIDs refuse it.
    pub fn without_project(document: &'a Path) -> Self {
        Self {
            document,
            project: None,
        }
    }

    /// The project UUID a step derives record UUIDs from. A project without
    /// one cannot be upgraded: its records would get UUIDs that differ on
    /// every branch.
    pub fn project(&self) -> Result<Uuid, String> {
        self.project.ok_or_else(|| {
            "the project has no \"uuid\" in steelgum.json, so no record UUID can be derived. Commit a project UUID first".to_owned()
        })
    }
}

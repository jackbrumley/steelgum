//! The material library as a registered document kind.

use crate::kinds::TextLayout;
use std::path::Path;

use serde_json::{Value, json};

use crate::identity::Uuid;
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, MigrationContext, NamedFile, Problem,
    Scope, Unheaded,
};

use super::{LIBRARY_VERSION, MATERIALS_FILE, MaterialError, MaterialLibrary};
use steelgum_platform::error_chain::ErrorChain;

/// The record kind in the name a migration derives a material UUID from,
/// `steelgum/material/ID`. Material labels are unique in the project.
const DERIVED_KIND: &str = "material";
/// The texture roles of version 1, whose values were project-relative paths.
const V1_TEXTURE_ROLES: [&str; 3] = ["base_color", "normal", "orm"];

impl EngineKind for MaterialLibrary {
    const ID: KindId = KindId::new("steelgum.surface-materials");
    const VERSION: u32 = LIBRARY_VERSION;
    const LABEL: &'static str = "Surface materials";
    const DESCRIPTION: &'static str = "The project's PBR surface materials: factors, optional 8-bit PNG texture maps named by their file UUIDs, and box-projected UVs. Scene objects name one with `material`.";
    const LOCATION: Location = Location::Fixed(MATERIALS_FILE);
    const SCOPE: Scope = Scope::Authored;
    // Version 1 predates the file header.
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: migrate_v1_identity,
        }]
    }

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        match self.validate().and_then(|()| match context.named_files {
            crate::kinds::NamedFiles::Check => self.texture_files(context.root).map(drop),
            crate::kinds::NamedFiles::Skip => Ok(()),
        }) {
            Ok(()) => Vec::new(),
            Err(error) => vec![Problem {
                pointer: self.pointer_to(&error),
                message: ErrorChain(&error).to_string(),
            }],
        }
    }

    fn named_files(&self) -> Vec<NamedFile> {
        let mut files = Vec::new();
        for (index, material) in self.materials.iter().enumerate() {
            for (role, uuid) in material.textures.files() {
                files.push(NamedFile::uuid(
                    format!("/materials/{index}/textures/{role}"),
                    uuid,
                ));
            }
        }
        files
    }
}

/// Version 2 gives each material a UUID and names textures by file UUID.
/// Both derive from the project UUID and the label or path they replace, so
/// every branch writes the same UUIDs. The identity migration writes the
/// sidecars of the texture files with the same derived UUIDs.
fn migrate_v1_identity(value: &mut Value, context: &MigrationContext<'_>) -> Result<(), String> {
    let project = context.project()?;
    let materials = value
        .get_mut("materials")
        .and_then(Value::as_array_mut)
        .ok_or("a version 1 library has a \"materials\" array")?;
    for (at, material) in materials.iter_mut().enumerate() {
        let material = material
            .as_object_mut()
            .ok_or_else(|| format!("materials/{at} is not an object"))?;
        let id = material
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("materials/{at} has no string \"id\""))?;
        let uuid = Uuid::derive(project, DERIVED_KIND, None, id);
        material.insert("uuid".into(), json!(uuid));
        let Some(textures) = material.get_mut("textures") else {
            continue;
        };
        let textures = textures
            .as_object_mut()
            .ok_or_else(|| format!("materials/{at}/textures is not an object"))?;
        for role in V1_TEXTURE_ROLES {
            let Some(path) = textures.get_mut(role) else {
                continue;
            };
            let file = path
                .as_str()
                .ok_or_else(|| format!("materials/{at}/textures/{role} is not a path"))?;
            *path = json!(crate::identity::files::derive(project, Path::new(file)));
        }
    }
    Ok(())
}

impl MaterialLibrary {
    /// The JSON Pointer of the value a library error is about.
    fn pointer_to(&self, error: &MaterialError) -> String {
        // A repeated ID is reported at its last use, the one that repeats.
        let material = |id: &str, field: &str| match self
            .materials
            .iter()
            .rposition(|material| material.id == id)
        {
            Some(index) => format!("/materials/{index}{field}"),
            None => "/materials".to_owned(),
        };
        let texture = |id: &str, role: &str| material(id, &format!("/textures/{role}"));
        match error {
            MaterialError::InvalidId(id) => material(id, "/id"),
            MaterialError::DuplicateUuid { second, .. } => material(second, "/uuid"),
            MaterialError::InvalidName(id) => material(id, "/name"),
            MaterialError::InvalidFactors(id) => material(id, ""),
            MaterialError::InvalidTile(id) => material(id, "/uv/tile_size"),
            MaterialError::Texture {
                material: id, role, ..
            }
            | MaterialError::UnknownTexture {
                material: id, role, ..
            } => texture(id, role),
            MaterialError::UnsupportedVersion(_) => "/version".to_owned(),
            _ => "/materials".to_owned(),
        }
    }
}

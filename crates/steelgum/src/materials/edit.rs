//! Validated, stale-checked writes of the material library.

use std::io;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::file_edit;
use crate::identity::files::{self, FileIndex};
use crate::identity::{Lookup, Uuid};
use crate::project::{ProjectError, resolve_project_path};

use super::{
    MATERIALS_FILE, MaterialError, MaterialLibrary, MaterialTextures, SurfaceMaterial,
    TextureFiles, UvMapping, check_texture,
};
use steelgum_platform::error_chain::ErrorChain;

/// A material to add or replace, as a tool or the editor gives it.
///
/// A replacement names the material by its `uuid`, which it keeps; its `id`
/// may change. A new material has no `uuid` yet: saving mints one, and
/// refuses one whose `id` a material already has, so a label never silently
/// stands in for the identity of the material it replaces.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialInput {
    #[serde(default)]
    pub uuid: Option<Uuid>,
    pub id: String,
    pub name: String,
    #[serde(default = "super::white")]
    pub base_color: [u8; 3],
    #[serde(default)]
    pub object_tint: bool,
    pub roughness: f32,
    #[serde(default)]
    pub metallic: f32,
    #[serde(default)]
    pub textures: TextureInput,
    pub uv: UvMapping,
}

/// Each texture as a project-relative PNG path, or the file UUID a tool
/// showed. A path gets a `.uid` sidecar when it has none yet.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextureInput {
    #[serde(default)]
    pub base_color: Option<String>,
    #[serde(default)]
    pub normal: Option<String>,
    #[serde(default)]
    pub orm: Option<String>,
}

/// The library text on either side of an edit.
#[derive(Debug)]
pub struct MaterialEditReceipt {
    pub before: Option<String>,
    pub after: String,
    /// True when the edit added a material rather than replacing one.
    pub created: bool,
    /// The material as saved, with its UUID and texture file UUIDs.
    pub material: SurfaceMaterial,
    /// The project file of every texture in the saved library.
    pub texture_files: TextureFiles,
}

/// The index of the material `input` replaces, or `None` for a new one.
fn replaced(
    library: &MaterialLibrary,
    input: &MaterialInput,
) -> Result<Option<usize>, MaterialError> {
    match input.uuid {
        Some(uuid) => library
            .materials
            .iter()
            .position(|material| material.uuid == uuid)
            .map(Some)
            .ok_or(MaterialError::UnknownUuid(uuid)),
        None => match library
            .materials
            .iter()
            .find(|material| material.id == input.id)
        {
            Some(material) => Err(MaterialError::ReplacedWithoutUuid {
                id: input.id.clone(),
                uuid: material.uuid,
            }),
            None => Ok(None),
        },
    }
}

/// Add a material, or replace the one its `uuid` names, in the library text
/// the caller read.
///
/// `expected` is the library text the caller saw, or `None` when the project
/// had no library. The whole library, including every texture file, is
/// validated before anything is written. A texture named by a path that has
/// no sidecar yet gets one just before the library is written.
pub fn save_material(
    root: &Path,
    expected: Option<&str>,
    input: MaterialInput,
) -> Result<MaterialEditReceipt, MaterialError> {
    let path = root.join(MATERIALS_FILE);
    let current = read_current(&path)?;
    if current.as_deref() != expected {
        return Err(MaterialError::Stale);
    }
    let mut library = match &current {
        Some(text) => MaterialLibrary::parse(text)?,
        None => MaterialLibrary::empty(),
    };
    let existing = replaced(&library, &input)?;
    let uuid = existing.map_or_else(Uuid::mint, |at| library.materials[at].uuid);
    let textures = resolve_textures(root, &input.id, &input.textures)?;
    let mut material = SurfaceMaterial {
        id: input.id,
        uuid,
        name: input.name,
        base_color: input.base_color,
        object_tint: input.object_tint,
        roughness: input.roughness,
        metallic: input.metallic,
        textures: MaterialTextures::default(),
        uv: input.uv,
    };
    let at = match existing {
        Some(at) => at,
        None => {
            library.materials.push(material.clone());
            library.materials.len() - 1
        }
    };
    library.materials[at] = material.clone();
    // Every rule but the texture files holds before any sidecar is written.
    library.validate()?;
    material.textures = textures.identify(root)?;
    library.materials[at] = material.clone();
    let texture_files = library.texture_files(root)?;
    let mut after =
        serde_json::to_string_pretty(&library).map_err(|source| MaterialError::Parse {
            path: path.clone(),
            source,
        })?;
    after.push('\n');
    if current.as_deref() != Some(after.as_str()) {
        write_library(root, current.as_deref(), &after)?;
    }
    Ok(MaterialEditReceipt {
        before: current,
        after,
        created: existing.is_none(),
        material,
        texture_files,
    })
}

/// The textures of an input, each checked to be a PNG project file.
struct ResolvedTextures {
    base_color: Option<Texture>,
    normal: Option<Texture>,
    orm: Option<Texture>,
}

enum Texture {
    /// A file that already has a UUID.
    Known(Uuid),
    /// A file named by path that has no sidecar yet.
    Unidentified(PathBuf),
}

fn resolve_textures(
    root: &Path,
    material: &str,
    input: &TextureInput,
) -> Result<ResolvedTextures, MaterialError> {
    let named = [&input.base_color, &input.normal, &input.orm];
    let index = if named.iter().any(|texture| texture.is_some()) {
        Some(FileIndex::load(root)?)
    } else {
        None
    };
    let resolve = |role: &'static str, text: &Option<String>| -> Result<_, MaterialError> {
        match (text, &index) {
            (Some(text), Some(index)) => {
                resolve_texture(root, index, material, role, text).map(Some)
            }
            _ => Ok(None),
        }
    };
    Ok(ResolvedTextures {
        base_color: resolve("base_color", &input.base_color)?,
        normal: resolve("normal", &input.normal)?,
        orm: resolve("orm", &input.orm)?,
    })
}

/// One texture named by a file UUID or a path, checked to be a PNG.
fn resolve_texture(
    root: &Path,
    index: &FileIndex,
    material: &str,
    role: &'static str,
    text: &str,
) -> Result<Texture, MaterialError> {
    let lookup = Lookup::parse(text).map_err(|error| MaterialError::Texture {
        material: material.to_owned(),
        role,
        path: PathBuf::from(text),
        reason: ErrorChain(&error).to_string(),
    })?;
    match lookup {
        Lookup::Uuid(uuid) => {
            let path = index
                .path(uuid)
                .map_err(|_| MaterialError::UnknownTexture {
                    material: material.to_owned(),
                    role,
                    uuid,
                })?;
            check_texture(root, material, role, path)?;
            Ok(Texture::Known(uuid))
        }
        Lookup::Label(path) => {
            let path = PathBuf::from(path);
            check_texture(root, material, role, &path)?;
            Ok(match index.uuid(&path) {
                Some(uuid) => Texture::Known(uuid),
                None => Texture::Unidentified(path),
            })
        }
    }
}

impl ResolvedTextures {
    /// The texture UUIDs, writing a sidecar for each file that has none.
    fn identify(self, root: &Path) -> Result<MaterialTextures, MaterialError> {
        let identify = |texture: Option<Texture>| -> Result<Option<Uuid>, MaterialError> {
            Ok(match texture {
                None => None,
                Some(Texture::Known(uuid)) => Some(uuid),
                Some(Texture::Unidentified(path)) => Some(files::identify(root, &path)?.uuid),
            })
        };
        Ok(MaterialTextures {
            base_color: identify(self.base_color)?,
            normal: identify(self.normal)?,
            orm: identify(self.orm)?,
        })
    }
}

fn read_current(path: &Path) -> Result<Option<String>, MaterialError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(MaterialError::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

/// Replace the library if it still holds `expected`, or create it when the
/// caller saw none and none exists yet.
fn write_library(root: &Path, expected: Option<&str>, text: &str) -> Result<(), MaterialError> {
    let path = root.join(MATERIALS_FILE);
    let failed = |source| MaterialError::Write {
        path: path.clone(),
        source,
    };
    let written = match expected {
        Some(expected) => {
            let target = resolve_project_path(root, Path::new(MATERIALS_FILE)).map_err(
                |error| match error {
                    ProjectError::Read { source, .. }
                        if source.kind() == io::ErrorKind::NotFound =>
                    {
                        MaterialError::Stale
                    }
                    other => failed(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        ErrorChain(&other).to_string(),
                    )),
                },
            )?;
            file_edit::replace_unchanged(&path, &target, expected.as_bytes(), text.as_bytes())
        }
        None => {
            let folder = root.canonicalize().map_err(failed)?;
            file_edit::create_new(&folder.join(MATERIALS_FILE), text.as_bytes())
        }
    };
    if written.map_err(failed)? {
        Ok(())
    } else {
        Err(MaterialError::Stale)
    }
}

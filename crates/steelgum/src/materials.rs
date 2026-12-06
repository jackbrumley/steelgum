//! A project's surface material library: PBR factors, optional texture maps
//! and box-projected UVs, referenced by scene objects through stable IDs.
//!
//! The library lives in `materials.json` beside `steelgum.json`, the
//! registered kind `steelgum.surface-materials`. Each material is a record
//! with a UUID, and its textures name project files by their file UUIDs
//! (see [`crate::identity::files`]). Loading it resolves and checks every
//! texture file, so renderers receive a library they can draw.

use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use steelgum_platform::error_chain::ErrorChain;
use thiserror::Error;

#[cfg(test)]
use crate::SceneError;
use crate::identity::Uuid;
use crate::identity::files::{FileIdentityError, FileIndex};
use crate::project::{ProjectError, resolve_project_path};
use crate::{Scene, identity, valid_name};

mod assign;
mod edit;
mod kind;
#[cfg(test)]
mod tests;

pub(crate) use assign::{assign, resolve};
pub use edit::{MaterialEditReceipt, MaterialInput, TextureInput, save_material};

/// The library file, relative to the project root.
pub const MATERIALS_FILE: &str = "materials.json";
pub(crate) const LIBRARY_VERSION: u32 = 2;
pub const MAX_MATERIALS: usize = 256;
/// Largest accepted texture edge, in pixels.
pub const MAX_TEXTURE_EDGE: u32 = 8192;
const MAX_TEXTURE_BYTES: u64 = 64 * 1024 * 1024;
const TILE_RANGE: std::ops::RangeInclusive<f32> = 0.01..=1000.;

/// A project's surface materials, which scene objects name by `material`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialLibrary {
    /// Always `steelgum.surface-materials`.
    pub kind: String,
    pub version: u32,
    #[schemars(length(max = MAX_MATERIALS))]
    pub materials: Vec<SurfaceMaterial>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-steelgum-record" = "material"))]
pub struct SurfaceMaterial {
    /// Label: lowercase letters, digits, `-` and `_`, not shaped like a
    /// UUID, and unique in the library. Renameable; `uuid` is the identity.
    #[schemars(length(min = 1))]
    pub id: String,
    /// The material's identity. Tools mint it when they add the material,
    /// and it never changes.
    pub uuid: Uuid,
    /// Display name on one line.
    #[schemars(length(min = 1, max = crate::MAX_DISPLAY_NAME_LENGTH))]
    pub name: String,
    /// sRGB factor multiplied with the base colour texture.
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub base_color: [u8; 3],
    /// Also multiply by each object's own `color`, so one material can be painted many colours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub object_tint: bool,
    /// Perceptual roughness, multiplied with the ORM texture's green channel.
    #[schemars(range(min = 0, max = 1))]
    pub roughness: f32,
    /// Metallic factor, multiplied with the ORM texture's blue channel.
    #[serde(default)]
    #[schemars(range(min = 0, max = 1))]
    pub metallic: f32,
    #[serde(default, skip_serializing_if = "MaterialTextures::is_empty")]
    pub textures: MaterialTextures,
    pub uv: UvMapping,
}

/// 8-bit PNG project files, each named by its file UUID.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MaterialTextures {
    /// Albedo in sRGB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "asset"))]
    pub base_color: Option<Uuid>,
    /// Tangent-space normal map, OpenGL convention (green points up the image).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "asset"))]
    pub normal: Option<Uuid>,
    /// Linear occlusion (red), roughness (green) and metallic (blue).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "asset"))]
    pub orm: Option<Uuid>,
}

/// The project-relative file of each texture UUID a library names.
pub type TextureFiles = BTreeMap<Uuid, PathBuf>;

/// How texture coordinates are laid on an object's box faces.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UvMapping {
    pub projection: UvProjection,
    /// Metres covered by one repeat of the textures, on every face.
    #[schemars(range(min = 0.01, max = 1000))]
    pub tile_size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UvProjection {
    /// Each face is projected along its axis from world coordinates, so
    /// neighbouring boxes continue the same pattern and any size tiles evenly.
    WorldBox,
    /// As `world_box`, measured from the object's minimum corner, so the
    /// pattern moves with the object.
    ObjectBox,
}

#[derive(Debug, Error)]
pub enum MaterialError {
    #[error(transparent)]
    EngineKinds(#[from] crate::kinds::EngineKindsError),
    #[error("could not read {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error("could not parse {path}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("unsupported material library version {0}, expected {LIBRARY_VERSION}")]
    UnsupportedVersion(u32),
    #[error("{MATERIALS_FILE} {0}")]
    Version(crate::kinds::KindError),
    #[error("the texture files of {MATERIALS_FILE}")]
    Files(#[from] FileIdentityError),
    #[error("a material library holds at most {MAX_MATERIALS} materials")]
    TooMany,
    #[error(
        "material ID {0:?} must be unique, contain only lowercase ASCII letters, digits, hyphens, or underscores, and not be shaped like a UUID"
    )]
    InvalidId(String),
    #[error("materials {first:?} and {second:?} have the same UUID {uuid}")]
    DuplicateUuid {
        uuid: Uuid,
        first: String,
        second: String,
    },
    #[error("material {0:?} needs a display name of up to 128 characters on one line")]
    InvalidName(String),
    #[error("material {0:?} needs roughness and metallic factors from 0 to 1")]
    InvalidFactors(String),
    #[error("material {0:?} needs a tile size from 0.01 to 1000 metres")]
    InvalidTile(String),
    #[error("material {material:?} {role} texture {path}: {reason}")]
    Texture {
        material: String,
        role: &'static str,
        path: PathBuf,
        reason: String,
    },
    #[error(
        "material {material:?} {role} texture {uuid} names no project file: no sidecar holds that UUID"
    )]
    UnknownTexture {
        material: String,
        role: &'static str,
        uuid: Uuid,
    },
    #[error("object {object:?} uses material {material:?}, which {MATERIALS_FILE} does not define")]
    UnknownMaterial { object: String, material: String },
    #[error("{MATERIALS_FILE} defines no material {0:?}")]
    Undefined(String),
    #[error(
        "{MATERIALS_FILE} defines no material with the UUID {0}. Omit \"uuid\" to add a new material"
    )]
    UnknownUuid(Uuid),
    #[error(
        "{MATERIALS_FILE} already has a material {id:?}. To replace it, give its \"uuid\" {uuid}; to add a new material, choose another id"
    )]
    ReplacedWithoutUuid { id: String, uuid: Uuid },
    #[error("{MATERIALS_FILE} changed on disk. Read it again before editing")]
    Stale,
    #[error("could not save {path}")]
    Write { path: PathBuf, source: io::Error },
}

const fn white() -> [u8; 3] {
    [255; 3]
}

fn is_white(color: &[u8; 3]) -> bool {
    *color == white()
}

impl MaterialTextures {
    pub fn is_empty(&self) -> bool {
        self.files().next().is_none()
    }

    /// Each set texture's file UUID with its role name.
    pub fn files(&self) -> impl Iterator<Item = (&'static str, Uuid)> {
        [
            ("base_color", self.base_color),
            ("normal", self.normal),
            ("orm", self.orm),
        ]
        .into_iter()
        .filter_map(|(role, uuid)| Some((role, uuid?)))
    }
}

impl MaterialLibrary {
    /// An empty library at the current version.
    pub fn empty() -> Self {
        Self {
            kind: <Self as crate::kinds::EngineKind>::ID.as_str().to_owned(),
            version: LIBRARY_VERSION,
            materials: Vec::new(),
        }
    }

    /// Read and fully validate the project's library, or return `None` when it has none.
    pub fn load(root: &Path) -> Result<Option<Self>, MaterialError> {
        Ok(Self::load_with_text(root)?.map(|(library, _)| library))
    }

    /// The project's library checked by its own rules, without opening its
    /// texture files, for runs that draw nothing, such as rules-only
    /// playtests. Returns `None` when the project has no `materials.json`.
    pub fn load_definitions(root: &Path) -> Result<Option<Self>, MaterialError> {
        Ok(Self::read_definitions(root)?.map(|(library, _)| library))
    }

    /// The validated library and the exact text it was read from. Every
    /// texture file is resolved and checked.
    pub fn load_with_text(root: &Path) -> Result<Option<(Self, String)>, MaterialError> {
        let Some((library, text)) = Self::read_definitions(root)? else {
            return Ok(None);
        };
        library.texture_files(root)?;
        Ok(Some((library, text)))
    }

    fn read_definitions(root: &Path) -> Result<Option<(Self, String)>, MaterialError> {
        let path = root.join(MATERIALS_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(MaterialError::Read { path, source }),
        };
        let library = Self::parse(&text).map_err(|error| match error {
            MaterialError::Parse { source, .. } => MaterialError::Parse {
                path: path.clone(),
                source,
            },
            other => other,
        })?;
        Ok(Some((library, text)))
    }

    /// Parse and check the library's own rules, without touching texture
    /// files. Only the registered kind's current version is accepted.
    pub fn parse(text: &str) -> Result<Self, MaterialError> {
        let parse_error = |source| MaterialError::Parse {
            path: PathBuf::from(MATERIALS_FILE),
            source,
        };
        let value = crate::json_text::parse_value(text.as_bytes()).map_err(parse_error)?;
        crate::kinds::engine_kind::<Self>()?
            .require_current(&value)
            .map_err(MaterialError::Version)?;
        let library: Self = serde_json::from_value(value).map_err(parse_error)?;
        library.validate()?;
        Ok(library)
    }

    pub fn validate(&self) -> Result<(), MaterialError> {
        if self.version != LIBRARY_VERSION {
            return Err(MaterialError::UnsupportedVersion(self.version));
        }
        if self.materials.len() > MAX_MATERIALS {
            return Err(MaterialError::TooMany);
        }
        let mut ids = HashSet::new();
        let mut uuids: BTreeMap<Uuid, &str> = BTreeMap::new();
        for material in &self.materials {
            if !identity::valid_label(&material.id) || !ids.insert(material.id.as_str()) {
                return Err(MaterialError::InvalidId(material.id.clone()));
            }
            if let Some(first) = uuids.insert(material.uuid, &material.id) {
                return Err(MaterialError::DuplicateUuid {
                    uuid: material.uuid,
                    first: first.to_owned(),
                    second: material.id.clone(),
                });
            }
            material.validate()?;
        }
        Ok(())
    }

    /// The project file of every texture, each checked to be an 8-bit PNG
    /// inside the project within the size limits. Renderers draw from these
    /// paths.
    pub fn texture_files(&self, root: &Path) -> Result<TextureFiles, MaterialError> {
        let mut found = TextureFiles::new();
        if self
            .materials
            .iter()
            .all(|material| material.textures.is_empty())
        {
            return Ok(found);
        }
        let index = FileIndex::load(root)?;
        for material in &self.materials {
            for (role, uuid) in material.textures.files() {
                let path = index
                    .path(uuid)
                    .map_err(|_| MaterialError::UnknownTexture {
                        material: material.id.clone(),
                        role,
                        uuid,
                    })?;
                check_texture(root, &material.id, role, path)?;
                found.insert(uuid, path.to_owned());
            }
        }
        Ok(found)
    }

    pub fn material(&self, id: &str) -> Option<&SurfaceMaterial> {
        self.materials.iter().find(|material| material.id == id)
    }

    /// The material a scene object names by UUID.
    pub fn material_by_uuid(&self, uuid: Uuid) -> Option<&SurfaceMaterial> {
        self.materials.iter().find(|material| material.uuid == uuid)
    }

    /// The material a tool argument names: a UUID, or else a label.
    pub fn lookup(&self, text: &str) -> Option<&SurfaceMaterial> {
        match crate::identity::Lookup::parse(text).ok()? {
            crate::identity::Lookup::Uuid(uuid) => self.material_by_uuid(uuid),
            crate::identity::Lookup::Label(label) => self.material(&label),
        }
    }
}

impl SurfaceMaterial {
    fn validate(&self) -> Result<(), MaterialError> {
        if !valid_name(&self.name) {
            return Err(MaterialError::InvalidName(self.id.clone()));
        }
        if ![self.roughness, self.metallic]
            .into_iter()
            .all(|factor| (0. ..=1.).contains(&factor))
        {
            return Err(MaterialError::InvalidFactors(self.id.clone()));
        }
        if !TILE_RANGE.contains(&self.uv.tile_size) {
            return Err(MaterialError::InvalidTile(self.id.clone()));
        }
        Ok(())
    }
}

/// Check that a texture is a project-relative 8-bit PNG within the limits.
fn check_texture(
    root: &Path,
    material: &str,
    role: &'static str,
    path: &Path,
) -> Result<(), MaterialError> {
    let invalid = |reason: String| MaterialError::Texture {
        material: material.to_owned(),
        role,
        path: path.to_owned(),
        reason,
    };
    if crate::project::validate_relative(path).is_err()
        || path.extension().and_then(|extension| extension.to_str()) != Some("png")
    {
        return Err(invalid(format!(
            "the {role} texture must be a project-relative .png file"
        )));
    }
    let resolved = resolve_project_path(root, path).map_err(|error| match error {
        ProjectError::Read { source, .. } => invalid(ErrorChain(&source).to_string()),
        other => invalid(ErrorChain(&other).to_string()),
    })?;
    png_size(&resolved).map_err(invalid)?;
    Ok(())
}

/// Check that every object's material exists, so a renderer never meets an unknown ID.
pub fn check_references(
    library: Option<&MaterialLibrary>,
    scene: &Scene,
) -> Result<(), MaterialError> {
    for object in scene.objects() {
        if let Some(material) = &object.material
            && library
                .and_then(|library| library.material_by_uuid(*material))
                .is_none()
        {
            return Err(MaterialError::UnknownMaterial {
                object: object.id.clone(),
                material: material.to_string(),
            });
        }
    }
    Ok(())
}

/// The width and height a PNG's header records, or `None` when `bytes` do
/// not start with a PNG signature and its `IHDR` chunk.
pub fn png_dimensions(bytes: &[u8]) -> Option<[u32; 2]> {
    let header = bytes.get(..24)?;
    if header[..8] != *b"\x89PNG\r\n\x1a\n" || header[12..16] != *b"IHDR" {
        return None;
    }
    let edge = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    Some([edge(16), edge(20)])
}

/// Read a PNG's dimensions from its header and check the limits Steelgum renders.
pub fn png_size(path: &Path) -> Result<[u32; 2], String> {
    let length = std::fs::metadata(path)
        .map_err(|error| ErrorChain(&error).to_string())?
        .len();
    if length > MAX_TEXTURE_BYTES {
        return Err(format!(
            "the file is {length} bytes; the limit is {MAX_TEXTURE_BYTES}"
        ));
    }
    let mut header = [0_u8; 26];
    File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => "not a PNG file".to_owned(),
            _ => format!("could not read a PNG header: {}", ErrorChain(&error)),
        })?;
    let size = png_dimensions(&header).ok_or("not a PNG file")?;
    if !size
        .into_iter()
        .all(|edge| (1..=MAX_TEXTURE_EDGE).contains(&edge))
    {
        return Err(format!(
            "{} × {} pixels; each edge must be 1 to {MAX_TEXTURE_EDGE}",
            size[0], size[1]
        ));
    }
    if header[24] > 8 {
        return Err(format!(
            "{}-bit channels; save it with 8-bit channels",
            header[24]
        ));
    }
    Ok(size)
}

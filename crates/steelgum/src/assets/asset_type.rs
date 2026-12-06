//! The kinds of asset file Steelgum imports, and the maps of a PBR texture
//! set. The capability index names asset types by these IDs.

use std::path::Path;

use serde::{Deserialize, Serialize};

/// What kind of file an asset is, by its extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssetType {
    /// A glTF model: `.glb`, or `.gltf` with the files it names.
    Model,
    /// An 8-bit PNG texture map.
    Texture,
    /// A WAV sound clip.
    Audio,
}

impl AssetType {
    pub const ALL: [Self; 3] = [Self::Model, Self::Texture, Self::Audio];

    /// The name tools and filters use, such as `model`.
    pub fn id(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Texture => "texture",
            Self::Audio => "audio",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }

    /// The file extensions Steelgum imports for the type, lower case.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Model => &["glb", "gltf"],
            Self::Texture => &["png"],
            Self::Audio => &["wav"],
        }
    }

    /// The type of a file by its extension, ignoring case.
    pub fn of(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|kind| kind.extensions().contains(&extension.as_str()))
    }
}

/// A map in a PBR texture set, matching a surface material's textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TextureRole {
    /// Albedo in sRGB.
    BaseColor,
    /// Tangent-space normal map, OpenGL convention.
    Normal,
    /// Occlusion, roughness and metallic packed in red, green and blue.
    Orm,
}

impl TextureRole {
    pub const ALL: [Self; 3] = [Self::BaseColor, Self::Normal, Self::Orm];

    /// The role a texture set's file name suggests, such as `normal` for
    /// `Concrete034_NormalGL.png`, so a picker can fill the set in. A word
    /// of the name (split at `_`, `-`, `.` and spaces) must start with the
    /// role's word. A name that suggests none, or several, gives `None`.
    pub fn suggested_by(file_name: &str) -> Option<Self> {
        let name = file_name.to_ascii_lowercase();
        let name_words: Vec<&str> = name.split(['_', '-', '.', ' ']).collect();
        let words: [(Self, &[&str]); 3] = [
            (
                Self::BaseColor,
                &["basecolor", "albedo", "diffuse", "color", "colour"],
            ),
            (Self::Normal, &["normal"]),
            (Self::Orm, &["orm", "arm", "occlusionroughnessmetallic"]),
        ];
        let mut matches = words
            .into_iter()
            .filter(|(_, words)| {
                words
                    .iter()
                    .any(|word| name_words.iter().any(|part| part.starts_with(word)))
            })
            .map(|(role, _)| role);
        let role = matches.next()?;
        matches.next().is_none().then_some(role)
    }
}

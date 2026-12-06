//! Recipes: versioned, validated content steps a digital content creation
//! tool runs, such as building a blockout mesh, unwrapping UVs or baking
//! procedural textures.
//!
//! A recipe is a document of the registered kind `steelgum.recipe`, listed
//! in `steelgum.json` `data_documents`. It names one step type from the
//! engine-owned [`Step`] enum and that step's typed parameters. Inputs and
//! outputs are files in the project; a run writes its outputs as new files
//! and never edits an input in place.
//!
//! This module owns the format and its validation only, and needs no
//! Blender. `steelgum-blender` runs a recipe with the step's script shipped
//! inside Steelgum, and validates the files it makes.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::kinds::{
    EngineKind, FileBase, KindContext, KindId, Location, NamedFile, Problem, Scope, TextLayout,
    Unheaded,
};
use steelgum_platform::error_chain::ErrorChain;

mod check;
pub mod exchange;
pub mod mesh_steps;
pub mod texture_steps;

pub use mesh_steps::{
    Bevel, Blockout, BooleanCut, BooleanOperation, Decimate, FlatMaterial, LodLevel, Lods, Part,
    Shading, Shape, UnwrapMethod, UvUnwrap,
};
pub use texture_steps::{
    Background, Bake, BakeSource, Decal, DecalContent, DecalLayer, DecalPlacement, MapOutput,
    PbrMap, PreviewStyle, PreviewView, ProceduralMaterial, ProceduralTexture, RenderPreview,
    Surface, Wear,
};

/// The registered kind ID, also written at the top of every recipe.
pub const RECIPE_KIND: KindId = KindId::new("steelgum.recipe");
/// The recipe format version. The step scripts shipped with Steelgum read
/// exactly this version, so a script and the format change together.
pub const RECIPE_VERSION: u32 = 1;
/// The longest a recipe may let its tool run.
pub const MAX_TIMEOUT_SECONDS: u32 = 3600;

/// One content step for a digital content creation tool to run.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Always `steelgum.recipe`: recipes carry the file header from version 1.
    pub kind: String,
    pub version: u32,
    /// What the recipe makes, shown in the editor's recipe list.
    #[schemars(length(min = 1, max = 200))]
    pub label: String,
    /// The longest the tool may run, in seconds, before the run is stopped.
    #[schemars(range(min = 1, max = MAX_TIMEOUT_SECONDS))]
    pub timeout_seconds: u32,
    /// The step type and its parameters.
    pub step: Step,
}

/// The step types Steelgum ships. Each has a schema here and a script in
/// `steelgum-blender`, versioned together with this format.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    /// Build a mesh from primitives with transforms, booleans and bevels,
    /// as named parts in a hierarchy.
    Blockout(Blockout),
    /// Unwrap a model's UVs by smart projection or along seams at sharp edges.
    UvUnwrap(UvUnwrap),
    /// Bake a model's own materials, or a high-poly model's detail, to PBR maps.
    Bake(Bake),
    /// Reduce a model's triangle count.
    Decimate(Decimate),
    /// Write several reduced levels of detail of a model.
    Lods(Lods),
    /// Bake a parameterised procedural material with optional wear to PBR
    /// maps, on a tileable square or on a model's UVs.
    ProceduralTexture(ProceduralTexture),
    /// Project text or an image onto a model's base colour, for markings
    /// and numbers.
    Decal(Decal),
    /// Render a still image of a model.
    RenderPreview(RenderPreview),
}

/// Collects the files a step names; each step lists its own.
pub(crate) type FileSink<'a> = dyn FnMut(&str, &Path, FileRole, FileFormat) + 'a;

impl Step {
    /// The step type as recipes name it, such as `blockout`.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Blockout(_) => "blockout",
            Self::UvUnwrap(_) => "uv_unwrap",
            Self::Bake(_) => "bake",
            Self::Decimate(_) => "decimate",
            Self::Lods(_) => "lods",
            Self::ProceduralTexture(_) => "procedural_texture",
            Self::Decal(_) => "decal",
            Self::RenderPreview(_) => "render_preview",
        }
    }

    /// Every project file the step reads or writes, in a fixed order, with
    /// the JSON Pointer that names it in the recipe.
    pub fn files(&self) -> Vec<FileUse> {
        let mut files = Vec::new();
        let mut add = |pointer: &str, path: &Path, role, format| {
            files.push(FileUse {
                pointer: format!("/step{pointer}"),
                path: path.to_path_buf(),
                role,
                format,
            });
        };
        match self {
            Self::Blockout(step) => step.files(&mut add),
            Self::UvUnwrap(step) => step.files(&mut add),
            Self::Bake(step) => step.files(&mut add),
            Self::Decimate(step) => step.files(&mut add),
            Self::Lods(step) => step.files(&mut add),
            Self::ProceduralTexture(step) => step.files(&mut add),
            Self::Decal(step) => step.files(&mut add),
            Self::RenderPreview(step) => step.files(&mut add),
        }
        files
    }

    /// The files a run writes.
    pub fn outputs(&self) -> Vec<FileUse> {
        self.with_role(FileRole::Output)
    }

    /// The project files a run reads.
    pub fn inputs(&self) -> Vec<FileUse> {
        self.with_role(FileRole::Input)
    }

    fn with_role(&self, role: FileRole) -> Vec<FileUse> {
        self.files()
            .into_iter()
            .filter(|file| file.role == role)
            .collect()
    }
}

/// Whether a step reads or writes a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRole {
    Input,
    Output,
}

/// What a file a step names holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FileFormat {
    /// A glTF model: `.glb`, or `.gltf` for an input.
    Model,
    /// A PNG image. `size` is the exact pixel size the step writes; an
    /// input image has none.
    Image { size: Option<[u32; 2]> },
}

impl FileFormat {
    /// Whether a path's extension fits the format and role.
    pub fn accepts(self, path: &Path, role: FileRole) -> bool {
        let extension = path.extension().and_then(|extension| extension.to_str());
        matches!(
            (self, role, extension),
            (Self::Model, _, Some("glb"))
                | (Self::Model, FileRole::Input, Some("gltf"))
                | (Self::Image { .. }, _, Some("png"))
        )
    }

    /// The files the format accepts, for error messages.
    pub fn expected(self, role: FileRole) -> &'static str {
        match (self, role) {
            (Self::Model, FileRole::Input) => "a .glb or .gltf file",
            (Self::Model, FileRole::Output) => "a .glb file",
            (Self::Image { .. }, _) => "a .png file",
        }
    }
}

/// One file a step reads or writes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileUse {
    /// Where the recipe names the file, such as `/step/output`.
    pub pointer: String,
    /// The project-relative path.
    pub path: PathBuf,
    pub role: FileRole,
    pub format: FileFormat,
}

impl EngineKind for Recipe {
    const ID: KindId = RECIPE_KIND;
    const VERSION: u32 = RECIPE_VERSION;
    const LABEL: &'static str = "Recipe";
    const DESCRIPTION: &'static str = "One content step Steelgum runs in Blender: blockout (a mesh from primitives with booleans and bevels), uv_unwrap, bake (PBR maps from a model's materials or a high-poly model), decimate, lods, procedural_texture (camo, metal, fabric or rubber with edge scuffs, scratches and dirt, baked to PBR maps), decal (text or an image on a model's base colour) or render_preview. Inputs and outputs are project files; outputs are written as new files and inputs are never changed. Run it with steelgum_run_recipe.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        check::recipe(self, context)
    }

    fn named_files(&self) -> Vec<NamedFile> {
        self.step
            .inputs()
            .into_iter()
            .map(|input| NamedFile::path(input.pointer, input.path, FileBase::Project))
            .collect()
    }
}

/// Why a recipe file could not be loaded.
#[derive(Debug, thiserror::Error)]
pub enum RecipeError {
    #[error("could not read the recipe {path}")]
    Read {
        path: PathBuf,
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    #[error("{path} is not a valid recipe")]
    Invalid {
        path: PathBuf,
        source: crate::kinds::KindError,
    },
}

/// Load and check one recipe file from the project. With
/// [`crate::kinds::NamedFiles::Check`] every input must exist.
pub fn load(
    root: &Path,
    path: &Path,
    named_files: crate::kinds::NamedFiles,
) -> Result<Recipe, RecipeError> {
    let read = |source: Box<dyn std::error::Error + Send + Sync>| RecipeError::Read {
        path: path.to_owned(),
        source,
    };
    let file = crate::project::resolve_project_path(root, path).map_err(|e| read(Box::new(e)))?;
    let text = std::fs::read_to_string(&file).map_err(|e| read(Box::new(e)))?;
    let value = crate::json_text::parse_value(text.as_bytes()).map_err(|e| read(Box::new(e)))?;
    crate::kinds::load::<Recipe>(
        value,
        &KindContext {
            root,
            document: path,
            named_files,
        },
    )
    .map_err(|source| RecipeError::Invalid {
        path: path.to_owned(),
        source,
    })
}

/// The project-relative paths of every recipe the project lists, sorted.
pub fn list(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut recipes: Vec<PathBuf> = crate::documents::registered(root)
        .map_err(|error| ErrorChain(&error).to_string())?
        .into_iter()
        .filter(|(_, kind)| kind == RECIPE_KIND.as_str())
        .map(|(path, _)| path)
        .collect();
    recipes.sort();
    Ok(recipes)
}

#[cfg(test)]
mod tests;

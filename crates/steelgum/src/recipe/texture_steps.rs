//! The texture and image steps of a recipe: baking, procedural textures,
//! decals and preview renders.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{FileFormat, FileRole, FileSink};

/// The largest texture edge a step writes, in pixels.
pub const MAX_TEXTURE_SIZE: u32 = 8192;

/// One PBR map a step can bake.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PbrMap {
    /// sRGB colour.
    BaseColor,
    /// Greyscale, white is rough.
    Roughness,
    /// Greyscale, white is metal.
    Metallic,
    /// Tangent-space normals, OpenGL convention (+Y up), as glTF expects.
    Normal,
    /// Greyscale, black is fully occluded.
    AmbientOcclusion,
}

/// One map a step writes, and where.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MapOutput {
    pub map: PbrMap,
    /// The project-relative `.png` to write.
    pub output: PathBuf,
}

fn map_files(maps: &[MapOutput], size: u32, add: &mut FileSink<'_>) {
    for (index, map) in maps.iter().enumerate() {
        add(
            &format!("/maps/{index}/output"),
            &map.output,
            FileRole::Output,
            FileFormat::Image {
                size: Some([size, size]),
            },
        );
    }
}

/// Bake PBR maps onto a model's UVs.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bake {
    /// The model to bake onto. It needs UVs; run `uv_unwrap` first.
    pub input: PathBuf,
    pub source: BakeSource,
    /// The edge of each square map, in pixels.
    #[schemars(range(min = 16, max = MAX_TEXTURE_SIZE))]
    pub size: u32,
    #[schemars(length(min = 1, max = 5))]
    pub maps: Vec<MapOutput>,
    /// A `.glb` to write with the baked maps as its one material; a
    /// channel with no map is roughness 0.5 or metallic 0. Absent writes the
    /// maps only.
    pub model: Option<PathBuf>,
}

/// What a bake reads its detail from.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BakeSource {
    /// The input model's own materials, such as a blockout's flat colours.
    /// Ambient occlusion comes from its own shape.
    OwnMaterials,
    /// A detailed model placed over the input. Rays cast from the input's
    /// surface, out to `cage_extrusion` metres, pick up its shape. Bakes
    /// `normal`, `ambient_occlusion` and `base_color` only.
    HighPoly {
        mesh: PathBuf,
        #[schemars(range(min = 0, max = 10))]
        cage_extrusion: f64,
    },
}

impl Bake {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/input", &self.input, FileRole::Input, FileFormat::Model);
        if let BakeSource::HighPoly { mesh, .. } = &self.source {
            add("/source/mesh", mesh, FileRole::Input, FileFormat::Model);
        }
        map_files(&self.maps, self.size, add);
        if let Some(model) = &self.model {
            add("/model", model, FileRole::Output, FileFormat::Model);
        }
    }
}

/// Bake a procedural material to PBR maps.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProceduralTexture {
    pub surface: Surface,
    pub material: ProceduralMaterial,
    /// Wear laid over the material. Absent leaves it clean.
    pub wear: Option<Wear>,
    /// The edge of each square map, in pixels.
    #[schemars(range(min = 16, max = MAX_TEXTURE_SIZE))]
    pub size: u32,
    /// Picks the noise pattern: the same seed bakes the same maps.
    #[schemars(range(min = 0, max = 1_000_000))]
    pub seed: u32,
    #[schemars(length(min = 1, max = 5))]
    pub maps: Vec<MapOutput>,
}

/// What the texture is laid out on.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Surface {
    /// A square that tiles: the maps repeat seamlessly across its edges.
    Plane,
    /// A model's first UV map. Edge scuffs follow its edges.
    Mesh {
        input: PathBuf,
        /// A `.glb` to write with the baked maps as its material; a
        /// channel with no map is roughness 0.5 or metallic 0. Absent writes
        /// the maps only.
        model: Option<PathBuf>,
    },
}

/// A parameterised surface finish. Colours are linear RGB from 0 to 1.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProceduralMaterial {
    /// Blotches of two to five colours, such as woodland or desert camouflage.
    Camo {
        #[schemars(length(min = 2, max = 5))]
        colors: Vec<[f64; 3]>,
        /// Roughly how many blotches cross the texture.
        #[schemars(range(min = 0.5, max = 64))]
        scale: f64,
        #[schemars(range(min = 0, max = 1))]
        roughness: f64,
    },
    /// Bare or painted metal.
    Metal {
        color: [f64; 3],
        #[schemars(range(min = 0, max = 1))]
        roughness: f64,
        /// How strongly fine brushing lines streak the surface along U.
        #[schemars(range(min = 0, max = 1))]
        brushed: f64,
        /// How much the colour and roughness drift across the surface.
        #[schemars(range(min = 0, max = 1))]
        variation: f64,
    },
    /// Woven cloth.
    Fabric {
        color: [f64; 3],
        /// Threads across the texture in each direction.
        #[schemars(range(min = 4, max = 2048))]
        weave_scale: f64,
        #[schemars(range(min = 0, max = 1))]
        roughness: f64,
        #[schemars(range(min = 0, max = 1))]
        variation: f64,
    },
    /// Moulded rubber with a fine grain.
    Rubber {
        color: [f64; 3],
        #[schemars(range(min = 0, max = 1))]
        roughness: f64,
        /// How deep the grain bumps are.
        #[schemars(range(min = 0, max = 1))]
        grain: f64,
    },
}

/// Wear over a procedural material. Each amount runs from 0, none, to 1.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Wear {
    /// Worn paint along convex edges, showing `scuff_color`. Needs a
    /// `mesh` surface, which has edges.
    #[schemars(range(min = 0, max = 1))]
    pub edge_scuffs: f64,
    /// Thin scratches showing `scuff_color`.
    #[schemars(range(min = 0, max = 1))]
    pub scratches: f64,
    /// Patchy grime in `dirt_color`.
    #[schemars(range(min = 0, max = 1))]
    pub dirt: f64,
    /// What shows where paint wears through. Worn areas are metallic, as
    /// bare metal under paint.
    pub scuff_color: [f64; 3],
    pub dirt_color: [f64; 3],
}

impl ProceduralTexture {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        if let Surface::Mesh { input, .. } = &self.surface {
            add("/surface/input", input, FileRole::Input, FileFormat::Model);
        }
        map_files(&self.maps, self.size, add);
        if let Surface::Mesh {
            model: Some(model), ..
        } = &self.surface
        {
            add("/surface/model", model, FileRole::Output, FileFormat::Model);
        }
    }
}

/// Lay text or images over a model's base colour, through its UVs.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decal {
    /// The model to mark. It needs UVs, and each material's base colour is
    /// a colour or a texture.
    pub input: PathBuf,
    /// The `.glb` to write, using `base_color_output` as its base colour.
    pub output: PathBuf,
    /// The `.png` base colour map to write, the old colour with the decals.
    pub base_color_output: PathBuf,
    /// The edge of the square map, in pixels.
    #[schemars(range(min = 16, max = MAX_TEXTURE_SIZE))]
    pub size: u32,
    /// Laid in order, later ones on top.
    #[schemars(length(min = 1, max = 32))]
    pub decals: Vec<DecalLayer>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DecalLayer {
    pub content: DecalContent,
    pub placement: DecalPlacement,
}

/// What a decal shows.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DecalContent {
    /// One line of text in Blender's built-in font, filling the decal's
    /// height, on a clear background.
    Text {
        #[schemars(length(min = 1, max = 64))]
        text: String,
        /// Linear RGB from 0 to 1.
        color: [f64; 3],
    },
    /// A project `.png`; its alpha decides where it covers.
    Image { image: PathBuf },
}

/// Where a decal lands.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DecalPlacement {
    /// A rectangle in UV space, (0, 0) at the texture's bottom left.
    Uv {
        center: [f64; 2],
        /// Width and height as shares of the texture.
        size: [f64; 2],
        rotation_degrees: f64,
    },
    /// A projector in model space, like a slide projector: it looks along
    /// its local -Z with +Y up, after `rotation_degrees` (X, then Y, then
    /// Z), and paints surfaces within `depth` metres of its plane through
    /// the UVs they have.
    Projector {
        origin: [f64; 3],
        rotation_degrees: [f64; 3],
        /// Width and height in metres.
        size: [f64; 2],
        #[schemars(range(min = 0.0001, max = 100))]
        depth: f64,
    },
}

impl Decal {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/input", &self.input, FileRole::Input, FileFormat::Model);
        for (index, layer) in self.decals.iter().enumerate() {
            if let DecalContent::Image { image } = &layer.content {
                add(
                    &format!("/decals/{index}/content/image"),
                    image,
                    FileRole::Input,
                    FileFormat::Image { size: None },
                );
            }
        }
        add("/output", &self.output, FileRole::Output, FileFormat::Model);
        add(
            "/base_color_output",
            &self.base_color_output,
            FileRole::Output,
            FileFormat::Image {
                size: Some([self.size, self.size]),
            },
        );
    }
}

/// Render a still image of a model, lit or as a flat silhouette.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenderPreview {
    pub input: PathBuf,
    /// The `.png` to write.
    pub output: PathBuf,
    /// Width and height in pixels.
    pub size: [u32; 2],
    pub view: PreviewView,
    pub style: PreviewStyle,
    pub background: Background,
}

/// Where the orthographic camera looks from. The model fills the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreviewView {
    /// From -Z, Steelgum's forward, so a model facing forward shows its face.
    Front,
    /// From +Z.
    Back,
    /// From -X.
    Left,
    /// From +X.
    Right,
    /// From +Y.
    Top,
    /// From the front right and above.
    ThreeQuarter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PreviewStyle {
    /// The model's materials under a soft key light.
    Shaded,
    /// The model's outline in flat white, for icons.
    Silhouette,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Background {
    Transparent,
    /// A flat linear RGB colour.
    Color {
        color: [f64; 3],
    },
}

impl RenderPreview {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/input", &self.input, FileRole::Input, FileFormat::Model);
        add(
            "/output",
            &self.output,
            FileRole::Output,
            FileFormat::Image {
                size: Some(self.size),
            },
        );
    }
}

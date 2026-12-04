//! The mesh steps of a recipe: blockout, UV unwrap, decimate and levels of
//! detail.
//!
//! Positions and directions use the glTF frame Steelgum uses everywhere:
//! metres, +Y up and -Z forward. The step scripts convert to and from
//! Blender's Z-up frame.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{FileFormat, FileRole, FileSink};

/// Build a mesh from primitives, as named parts in a hierarchy.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Blockout {
    /// The project-relative `.glb` to write. Each solid part becomes a
    /// node named by its `id`, under its parent's node.
    pub output: PathBuf,
    /// The flat materials parts use, by `id`.
    #[schemars(length(min = 1, max = 64))]
    pub materials: Vec<FlatMaterial>,
    #[schemars(length(min = 1, max = 256))]
    pub parts: Vec<Part>,
}

/// A plain PBR material: one colour, metallic and roughness value.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlatMaterial {
    /// Unique among the recipe's materials; also the glTF material name.
    pub id: String,
    /// Linear RGB, each from 0 to 1.
    pub base_color: [f64; 3],
    #[schemars(range(min = 0, max = 1))]
    pub metallic: f64,
    #[schemars(range(min = 0, max = 1))]
    pub roughness: f64,
}

/// One primitive placed in the blockout.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Unique among the parts; the node name in the output.
    pub id: String,
    /// The part this one is placed relative to. Absent for a root part.
    pub parent: Option<String>,
    pub shape: Shape,
    /// Metres from the parent, or from the origin for a root part.
    pub translation: [f64; 3],
    /// Euler angles in degrees, applied about X, then Y, then Z.
    pub rotation_degrees: [f64; 3],
    /// A material `id` from `materials`.
    pub material: String,
    /// Round the part's edges after its booleans.
    pub bevel: Option<Bevel>,
    /// Other parts cut from or joined to this one, in order. A part any
    /// boolean names is a tool: it shapes others and is not written itself.
    /// Absent means none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = 32))]
    pub booleans: Vec<BooleanCut>,
    /// Flat faces, or normals smoothed across edges flatter than 30 degrees.
    pub shading: Shading,
}

/// A primitive shape, centred on its part's origin. Round shapes have their
/// axis along the part's +Y.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    /// Width (X), height (Y) and depth (Z) in metres.
    Box { size: [f64; 3] },
    Cylinder {
        #[schemars(range(min = 0.0001, max = 1000))]
        radius: f64,
        /// Length along +Y in metres.
        #[schemars(range(min = 0.0001, max = 1000))]
        depth: f64,
        #[schemars(range(min = 3, max = 256))]
        segments: u32,
    },
    Cone {
        #[schemars(range(min = 0, max = 1000))]
        radius_bottom: f64,
        #[schemars(range(min = 0, max = 1000))]
        radius_top: f64,
        #[schemars(range(min = 0.0001, max = 1000))]
        depth: f64,
        #[schemars(range(min = 3, max = 256))]
        segments: u32,
    },
    Sphere {
        #[schemars(range(min = 0.0001, max = 1000))]
        radius: f64,
        #[schemars(range(min = 3, max = 256))]
        segments: u32,
        #[schemars(range(min = 2, max = 128))]
        rings: u32,
    },
    /// A ring around +Y.
    Torus {
        #[schemars(range(min = 0.0001, max = 1000))]
        major_radius: f64,
        #[schemars(range(min = 0.0001, max = 1000))]
        minor_radius: f64,
        #[schemars(range(min = 3, max = 256))]
        major_segments: u32,
        #[schemars(range(min = 3, max = 128))]
        minor_segments: u32,
    },
}

/// Rounded edges.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Bevel {
    /// How far the rounding reaches from each edge, in metres.
    #[schemars(range(min = 0.0001, max = 10))]
    pub width: f64,
    #[schemars(range(min = 1, max = 16))]
    pub segments: u32,
}

/// One boolean with another part.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BooleanCut {
    pub operation: BooleanOperation,
    /// The tool part's `id`.
    pub part: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BooleanOperation {
    /// Cut the tool's volume away.
    Difference,
    /// Join the tool's volume on.
    Union,
    /// Keep only the volume both share.
    Intersect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shading {
    Flat,
    Smooth,
}

impl Blockout {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/output", &self.output, FileRole::Output, FileFormat::Model);
    }

    /// Whether some boolean names the part, so it only shapes others.
    pub fn is_tool(&self, id: &str) -> bool {
        self.parts
            .iter()
            .flat_map(|part| &part.booleans)
            .any(|cut| cut.part == id)
    }
}

/// Unwrap a model's UVs into its first UV map, replacing any there.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UvUnwrap {
    pub input: PathBuf,
    /// The `.glb` to write, with the new UVs.
    pub output: PathBuf,
    pub method: UnwrapMethod,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum UnwrapMethod {
    /// Split the surface where faces turn more than the angle limit and
    /// project each piece flat. Good for hard-surface models.
    SmartProject {
        #[schemars(range(min = 1, max = 89))]
        angle_limit_degrees: f64,
        /// Space between islands, as a share of the texture.
        #[schemars(range(min = 0, max = 0.25))]
        island_margin: f64,
    },
    /// Mark seams on edges sharper than the angle, then unwrap the pieces
    /// with least distortion. Good for organic and fabric surfaces.
    Seams {
        #[schemars(range(min = 1, max = 179))]
        seam_angle_degrees: f64,
        #[schemars(range(min = 0, max = 0.25))]
        island_margin: f64,
    },
}

impl UvUnwrap {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/input", &self.input, FileRole::Input, FileFormat::Model);
        add("/output", &self.output, FileRole::Output, FileFormat::Model);
    }
}

/// Reduce a model's triangle count by collapsing edges.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decimate {
    pub input: PathBuf,
    pub output: PathBuf,
    /// The share of triangles to keep, above 0 and below 1.
    #[schemars(range(min = 0.001, max = 0.999))]
    pub ratio: f64,
}

impl Decimate {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/input", &self.input, FileRole::Input, FileFormat::Model);
        add("/output", &self.output, FileRole::Output, FileFormat::Model);
    }
}

/// Write reduced levels of detail of a model, most detailed first.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lods {
    pub input: PathBuf,
    #[schemars(length(min = 1, max = 8))]
    pub levels: Vec<LodLevel>,
}

/// One level of detail.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LodLevel {
    /// The share of the input's triangles to keep. Each level keeps fewer
    /// than the one before.
    #[schemars(range(min = 0.001, max = 0.999))]
    pub ratio: f64,
    pub output: PathBuf,
}

impl Lods {
    pub(super) fn files(&self, add: &mut FileSink<'_>) {
        add("/input", &self.input, FileRole::Input, FileFormat::Model);
        for (index, level) in self.levels.iter().enumerate() {
            add(
                &format!("/levels/{index}/output"),
                &level.output,
                FileRole::Output,
                FileFormat::Model,
            );
        }
    }
}

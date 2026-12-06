//! glTF models for Steelgum's agent tools, without Bevy.
//!
//! [`Model::load`] reads a `.glb` or `.gltf` file into plain arrays: the node
//! tree, meshes, materials, skins and animation clips. On top of that:
//!
//! - [`Model::skeleton`] and [`Model::clip`] turn its skins and animations
//!   into `steelgum::animation` skeletons and clips, which do the posing.
//! - [`images`] decodes the PNG and JPEG textures its materials name.
//! - [`inspect`] reports what an asset contains, for `steelgum_inspect_asset`,
//!   and [`import_check`] summarises a model for `steelgum_import_asset`.
//! - [`pose`] lays explicit joint overrides over a sampled pose, and [`fit`]
//!   recovers a pose from a mesh posed elsewhere.
//! - [`skinning`] skins meshes on the CPU, binding every skinned asset to
//!   one skeleton by joint name.
//! - [`static_model`] reads a model asset as fixed geometry: the one reader
//!   of a scene's model bindings.
//! - [`clearance`] measures how close one posed mesh comes to another.
//! - [`rebuild_skeleton`] rebuilds a skinned asset's joint hierarchy from a reference
//!   skeleton, keeping its bind pose.
//! - [`motion`] tracks joints over a clip, finds ground contacts and
//!   measures how far a planted joint slides.
//!
//! The renderer draws the posed result as static geometry, so posing,
//! binding and measuring stay testable without a GPU.

pub mod clearance;
pub mod fit;
mod glb;
pub mod images;
pub mod import_check;
pub mod inspect;
mod load;
mod material;
mod math;
mod mesh;
pub mod motion;
pub mod pose;
pub mod rebuild_skeleton;
mod skeleton;
pub mod skinning;
pub mod static_model;
mod tangents;

#[cfg(test)]
mod clearance_tests;
#[cfg(test)]
mod clip_tests;
#[cfg(test)]
mod fixture;
#[cfg(test)]
mod material_tests;
#[cfg(test)]
mod rebuild_skeleton_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod textured_fixture;

pub use load::{Animation, Channel, Interpolation, Mesh, Model, Node, Primitive, Property, Skin};
pub use material::{Material, Texture};
pub use math::Aabb;

/// A model that could not be read, or a request it cannot satisfy.
#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("Could not read {path}")]
    Io {
        path: String,
        source: std::io::Error,
    },
    #[error("{path} is not a valid glTF file")]
    Gltf { path: String, source: gltf::Error },
    #[error("{0}")]
    Invalid(String),
}

impl ModelError {
    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }
}

pub type Result<T, E = ModelError> = std::result::Result<T, E>;

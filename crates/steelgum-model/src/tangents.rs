//! MikkTSpace tangents for primitives whose normal map has none in the file,
//! as glTF asks of a renderer and as normal map bakers expect.

mod mikktspace;

use glam::Vec3;

use self::mikktspace::TangentSpace;
use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

/// Tangents with the bitangent sign in `w`, from triangle positions,
/// normals and the UV set the normal map reads.
pub(crate) fn generate(
    positions: &[Vec3],
    normals: &[Vec3],
    uvs: &[[f32; 2]],
    indices: &[u32],
) -> Result<Vec<[f32; 4]>> {
    let mut geometry = Geometry {
        positions,
        normals,
        uvs,
        indices,
        tangents: vec![[0.; 4]; positions.len()],
    };
    if indices.len() < 3 {
        return Err(ModelError::invalid(
            "it has no triangles to generate tangents from",
        ));
    }
    mikktspace::generate_tangents(&mut geometry).map_err(|error| {
        ModelError::invalid(format!(
            "its tangents could not be generated: {}",
            ErrorChain(&error)
        ))
    })?;
    // MikkTSpace reports the sign for a left-handed bitangent; glTF's is right-handed.
    for tangent in &mut geometry.tangents {
        tangent[3] = -tangent[3];
    }
    Ok(geometry.tangents)
}

struct Geometry<'a> {
    positions: &'a [Vec3],
    normals: &'a [Vec3],
    uvs: &'a [[f32; 2]],
    indices: &'a [u32],
    tangents: Vec<[f32; 4]>,
}

impl Geometry<'_> {
    fn vertex(&self, face: usize, corner: usize) -> usize {
        self.indices[face * 3 + corner] as usize
    }
}

impl mikktspace::Geometry for Geometry<'_> {
    fn num_faces(&self) -> usize {
        self.indices.len() / 3
    }

    fn num_vertices_of_face(&self, _face: usize) -> usize {
        3
    }

    fn position(&self, face: usize, vert: usize) -> [f32; 3] {
        self.positions[self.vertex(face, vert)].to_array()
    }

    fn normal(&self, face: usize, vert: usize) -> [f32; 3] {
        self.normals[self.vertex(face, vert)].to_array()
    }

    fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2] {
        self.uvs[self.vertex(face, vert)]
    }

    /// A vertex only on degenerate triangles gets no tangent space. Its
    /// triangles have no area to draw, so the reference's default serves.
    fn set_tangent(&mut self, tangent_space: Option<TangentSpace>, face: usize, vert: usize) {
        let vertex = self.vertex(face, vert);
        self.tangents[vertex] = tangent_space
            .unwrap_or(TangentSpace::DEFAULT)
            .tangent_encoded();
    }
}

#[cfg(test)]
#[path = "tangents_tests.rs"]
mod tests;

//! MikkTSpace tangents for primitives whose normal map has none in the file,
//! as glTF asks of a renderer and as normal map bakers expect.

use glam::Vec3;

use crate::{ModelError, Result};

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
    bevy_mikktspace::generate_tangents(&mut geometry).map_err(|_| {
        ModelError::invalid("its triangles are not suitable for tangent generation")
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

impl bevy_mikktspace::Geometry for Geometry<'_> {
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

    fn set_tangent(
        &mut self,
        tangent_space: Option<bevy_mikktspace::TangentSpace>,
        face: usize,
        vert: usize,
    ) {
        let vertex = self.vertex(face, vert);
        // A vertex only on degenerate triangles gets no tangent space. Its
        // triangles have no area to draw, so MikkTSpace's default serves, as
        // in Bevy's own tangent generation.
        self.tangents[vertex] = match tangent_space {
            Some(space) => space.tangent_encoded(),
            None => bevy_mikktspace::TangentSpace::default().tangent_encoded(),
        };
    }
}

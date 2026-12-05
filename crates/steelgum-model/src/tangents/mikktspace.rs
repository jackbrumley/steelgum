//! Mikkelsen's tangent space algorithm (MikkTSpace) in safe Rust: the tangent
//! basis glTF asks renderers to generate for a normal map, and the one
//! normal-map bakers assume.
//!
//! Copied into Steelgum from bevy_mikktspace 1.0.0
//! (<https://github.com/bevyengine/bevy_mikktspace>, crates.io version 1.0.0,
//! licensed MIT OR Apache-2.0; Steelgum uses it under the MIT licence below),
//! so that steelgum-model stays free of every Bevy crate. Its output is
//! byte-for-byte that of the reference C implementation; the tests in
//! `tangents_tests.rs` pin it.
//!
//! > Copyright (c) 2017 The mikktspace Library Developers
//! >
//! > Permission is hereby granted, free of charge, to any person obtaining a
//! > copy of this software and associated documentation files (the
//! > "Software"), to deal in the Software without restriction, including
//! > without limitation the rights to use, copy, modify, merge, publish,
//! > distribute, sublicense, and/or sell copies of the Software, and to
//! > permit persons to whom the Software is furnished to do so, subject to
//! > the following conditions:
//! >
//! > The above copyright notice and this permission notice shall be included
//! > in all copies or substantial portions of the Software.
//! >
//! > THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
//! > OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! > MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
//! > IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
//! > CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
//! > TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
//! > SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
//!
//! Altered by Steelgum: the `Ops` maths abstraction and the feature flags are
//! removed, only the reference-exact paths are kept, and the code is split
//! into smaller files.
//!
//! This code is a Rust reimplementation of <https://github.com/mmikk/MikkTSpace>.
//! The copyright notice below reflects that history, and should not be removed.
//!
//! > Copyright (C) 2011 by Morten S. Mikkelsen
//! >
//! > This software is provided 'as-is', without any express or implied
//! > warranty.  In no event will the authors be held liable for any damages
//! > arising from the use of this software.
//! >
//! > Permission is granted to anyone to use this software for any purpose,
//! > including commercial applications, and to alter it and redistribute it
//! > freely, subject to the following restrictions:
//! >
//! > 1. The origin of this software must not be misrepresented; you must not
//! >    claim that you wrote the original software. If you use this software
//! >    in a product, an acknowledgment in the product documentation would be
//! >    appreciated but is not required.
//! > 2. Altered source versions must be plainly marked as such, and must not be
//! >    misrepresented as being the original software.
//! > 3. This notice may not be removed or altered from any source distribution.

#![forbid(unsafe_code)]

mod edge_sort;
mod face_vertex;
mod groups;
mod neighbors;
mod raw_tangent_space;
mod tangent_spaces;
mod triangles;
mod vector;
mod weld;

use self::{
    face_vertex::FaceVertex, tangent_spaces::generate_tangent_spaces, triangles::triangle_infos,
    vector::Vec3, weld::weld_vertices,
};

/// bevy_mikktspace's `generate_tangents` groups with an angular threshold of
/// 180 degrees, whose cosine is -1: tangents always agree unless opposite.
const LINEAR_THRESHOLD: f32 = -1.;

/// How the algorithm reads geometry and writes back tangent spaces.
pub(crate) trait Geometry {
    /// The number of faces. Faces that are not triangles or quads are
    /// ignored.
    fn num_faces(&self) -> usize;

    /// The number of vertices of `face`, in `0..num_faces()`.
    fn num_vertices_of_face(&self, face: usize) -> usize;

    /// The position of vertex `vert` (`0..=2`, or `0..=3` for a quad) of `face`.
    fn position(&self, face: usize, vert: usize) -> [f32; 3];

    /// The unit normal of vertex `vert` of `face`.
    fn normal(&self, face: usize, vert: usize) -> [f32; 3];

    /// The texture coordinate of vertex `vert` of `face`.
    fn tex_coord(&self, face: usize, vert: usize) -> [f32; 2];

    /// Receives the tangent space of vertex `vert` of `face`, or `None` where
    /// the algorithm finds none (typically a degenerate face with no healthy
    /// neighbour to borrow from), leaving the choice of default to the caller.
    fn set_tangent(&mut self, tangent_space: Option<TangentSpace>, face: usize, vert: usize);
}

/// A broken internal rule of the algorithm: a bug in this module, reported
/// as an error instead of a panic.
#[derive(Debug, thiserror::Error)]
#[error("tangent generation broke an internal rule: {reason}")]
pub(crate) struct Broken {
    reason: &'static str,
}

impl Broken {
    fn new(reason: &'static str) -> Self {
        Self { reason }
    }
}

/// The generated tangent of one face corner.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct TangentSpace {
    tangent: [f32; 3],
    is_orientation_preserving: bool,
}

impl TangentSpace {
    /// The reference's value for a corner it finds no tangent space for.
    pub(crate) const DEFAULT: Self = Self {
        tangent: [1., 0., 0.],
        is_orientation_preserving: false,
    };

    /// The unit tangent with the bitangent's sign in `w`: 1 where the
    /// texture mapping preserves orientation, -1 where it mirrors.
    pub(crate) fn tangent_encoded(&self) -> [f32; 4] {
        let sign = if self.is_orientation_preserving {
            1.
        } else {
            -1.
        };
        [self.tangent[0], self.tangent[1], self.tangent[2], sign]
    }
}

/// Generates the tangent space of every corner of every triangle and quad
/// and hands each to [`Geometry::set_tangent`].
pub(crate) fn generate_tangents(context: &mut impl Geometry) -> Result<(), Broken> {
    let faces_total = context.num_faces();
    let tangent_spaces = generate_tangent_space(&*context, faces_total)?;

    let mut index = 0;
    for face in 0..faces_total {
        let vertices = context.num_vertices_of_face(face);
        if vertices != 3 && vertices != 4 {
            continue;
        }
        for vert in 0..vertices {
            let tangent_space = tangent_spaces[index].map(|space| TangentSpace {
                tangent: [space.value.s.x, space.value.s.y, space.value.s.z],
                is_orientation_preserving: space.orientation_preserving,
            });
            context.set_tangent(tangent_space, face, vert);
            index += 1;
        }
    }
    Ok(())
}

/// The tangent spaces, in face and corner order. Reads the geometry only.
fn generate_tangent_space(
    context: &impl Geometry,
    faces_total: usize,
) -> Result<Vec<Option<tangent_spaces::VertexTangentSpace>>, Broken> {
    let mut infos = triangle_infos(context, faces_total);

    // Healthy triangles first, then degenerate ones, each in face order.
    infos.sort_by_key(|info| (info.is_degenerate, info.tangent_spaces_offset));
    let partition = infos.partition_point(|info| !info.is_degenerate);
    let (triangles_good, triangles_degenerate) = infos.split_at_mut(partition);

    // Weld identical corners (position, normal, texture coordinate). Built
    // after the split, so the list is split the same way.
    let mut triangle_vertices = triangles_good
        .iter()
        .chain(triangles_degenerate.iter())
        .flat_map(|info| {
            info.vertex_indices()
                .map(|vertex| FaceVertex::new(info.original_face_index, vertex))
        })
        .collect::<Vec<_>>();
    weld_vertices(context, &mut triangle_vertices);

    generate_tangent_spaces(
        triangles_good,
        triangles_degenerate,
        &triangle_vertices,
        LINEAR_THRESHOLD,
        context,
    )
}

fn position_of(context: &impl Geometry, corner: FaceVertex) -> Vec3 {
    context
        .position(corner.face(), corner.vertex() as usize)
        .into()
}

fn normal_of(context: &impl Geometry, corner: FaceVertex) -> Vec3 {
    context
        .normal(corner.face(), corner.vertex() as usize)
        .into()
}

fn tex_coord_of(context: &impl Geometry, corner: FaceVertex) -> [f32; 2] {
    context.tex_coord(corner.face(), corner.vertex() as usize)
}

//! Splits faces into triangles and gives each its first-order tangent,
//! orientation and degeneracy.
//!
//! Altered from bevy_mikktspace 1.0.0 (MIT licence, notice in
//! `tangents/mikktspace.rs`): Steelgum removed its `Ops` maths abstraction and
//! its feature flags, keeps only the reference-exact paths and splits it into
//! smaller files.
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

use std::cmp::Ordering;

use super::{
    Geometry,
    face_vertex::FaceVertex,
    position_of,
    raw_tangent_space::RawTangentSpace,
    tex_coord_of,
    vector::{Vec3, not_zero},
};

#[derive(Clone, Copy)]
pub(super) struct TriangleInfo {
    /// The neighbouring triangle across each _edge_ of this one, if any:
    /// `face_neighbors[n] = Some(a)` means edge `n` is shared with triangle `a`.
    pub(super) face_neighbors: [Option<usize>; 3],
    /// The group each vertex of this triangle belongs to, if any.
    pub(super) assigned_group: [Option<usize>; 3],
    /// First-order tangent and bitangent of this triangle.
    pub(super) tangent: RawTangentSpace,
    /// The face this triangle came from.
    pub(super) original_face_index: usize,
    /// Index of the face's first vertex in the list of tangent spaces; the
    /// face's other vertices follow it.
    pub(super) tangent_spaces_offset: usize,
    /// The vertex of its quad this triangle leaves out, or `None` for a
    /// triangle face.
    pub(super) missing_vertex: Option<u8>,
    /// One or more corners coincide, so the triangle is a line or a point.
    pub(super) is_degenerate: bool,
    /// This triangle's quad has exactly one degenerate triangle.
    pub(super) quad_with_one_degenerate_triangle: bool,
    /// The triangle's own tangent is unusable, so it may join any neighbour's
    /// group regardless of the usual rules.
    pub(super) group_with_any: bool,
    pub(super) orientation_preserving: bool,
}

impl TriangleInfo {
    pub(super) fn vertex_indices(&self) -> [u8; 3] {
        match self.missing_vertex {
            None | Some(3) => [0, 1, 2],
            Some(0) => [1, 2, 3],
            Some(1) => [0, 2, 3],
            Some(2) => [0, 1, 3],
            Some(vertex) => panic!("a quad has no vertex {vertex}"),
        }
    }
}

/// One face as one triangle, or a quad as two.
type FaceTriangles = [Option<TriangleInfo>; 2];

/// Every triangle and quad face as triangles, in face order. Faces with any
/// other vertex count are skipped, as in the reference.
pub(super) fn triangle_infos(context: &impl Geometry, faces_total: usize) -> Vec<TriangleInfo> {
    let mut infos = Vec::new();
    let mut tangent_spaces_offset = 0;
    for face in 0..faces_total {
        let vertices = context.num_vertices_of_face(face);
        if vertices != 3 && vertices != 4 {
            continue;
        }
        let mut triangles = triangulate(context, face, vertices == 4, tangent_spaces_offset);
        tangent_spaces_offset += vertices;
        mark_degenerate(context, &mut triangles);
        for info in triangles.iter_mut().flatten() {
            first_order_tangent(context, info);
        }
        match_quad_orientation(context, &mut triangles);
        infos.extend(triangles.into_iter().flatten());
    }
    infos
}

fn triangulate(
    context: &impl Geometry,
    face: usize,
    is_quad: bool,
    tangent_spaces_offset: usize,
) -> FaceTriangles {
    let info = TriangleInfo {
        face_neighbors: [None; 3],
        assigned_group: [None; 3],
        tangent: RawTangentSpace::ZERO,
        original_face_index: face,
        tangent_spaces_offset,
        missing_vertex: None,
        is_degenerate: false,
        quad_with_one_degenerate_triangle: false,
        group_with_any: false,
        orientation_preserving: false,
    };
    if !is_quad {
        return [Some(info), None];
    }

    // Split the quad along its shorter diagonal, so the result does not
    // depend on the order its vertices are listed in.
    let corners = [0, 1, 2, 3].map(|vertex| FaceVertex::new(face, vertex));
    let tex_coords = corners.map(|corner| tex_coord_of(context, corner));
    let diagonals =
        [(2, 0), (3, 1)].map(|(a, b)| [0, 1].map(|axis| tex_coords[a][axis] - tex_coords[b][axis]));
    let lengths = diagonals.map(|d| d[0] * d[0] + d[1] * d[1]);

    let diagonal_is_02 = match lengths[0].partial_cmp(&lengths[1]) {
        Some(Ordering::Less) => true,
        Some(Ordering::Greater) => false,
        _ => {
            let positions = corners.map(|corner| position_of(context, corner));
            let lengths =
                [(2, 0), (3, 1)].map(|(a, b)| (positions[a] - positions[b]).length_squared());
            lengths[1] >= lengths[0]
        }
    };

    let (mut a, mut b) = (info, info);
    if diagonal_is_02 {
        a.missing_vertex = Some(3);
        b.missing_vertex = Some(1);
    } else {
        a.missing_vertex = Some(2);
        b.missing_vertex = Some(0);
    }
    [Some(a), Some(b)]
}

/// Marks triangles with coincident corners, and a quad with exactly one such
/// triangle.
fn mark_degenerate(context: &impl Geometry, triangles: &mut FaceTriangles) {
    for info in triangles.iter_mut().flatten() {
        let p = info
            .vertex_indices()
            .map(|vertex| context.position(info.original_face_index, vertex as usize));
        if p[0] == p[1] || p[1] == p[2] || p[2] == p[0] {
            info.is_degenerate = true;
        }
    }
    if let [Some(a), Some(b)] = triangles
        && a.is_degenerate != b.is_degenerate
    {
        a.quad_with_one_degenerate_triangle = true;
        b.quad_with_one_degenerate_triangle = true;
    }
}

/// The triangle's tangent and bitangent from its positions and texture
/// coordinates (equations 18 and 19 of Mikkelsen's thesis), and whether the
/// mapping preserves orientation.
fn first_order_tangent(context: &impl Geometry, info: &mut TriangleInfo) {
    if info.is_degenerate {
        return;
    }
    let face = info.original_face_index;
    let v = info
        .vertex_indices()
        .map(|vertex| Vec3::from(context.position(face, vertex as usize)));
    let tx = info
        .vertex_indices()
        .map(|vertex| context.tex_coord(face, vertex as usize));

    let d_tx = [1, 2].map(|corner| [0, 1].map(|axis| tx[corner][axis] - tx[0][axis]));
    let d_v = [1, 2].map(|corner| v[corner] - v[0]);

    let signed_area_double = d_tx[0][0] * d_tx[1][1] - d_tx[0][1] * d_tx[1][0];
    let area_double = signed_area_double.abs();

    let s = (d_tx[1][1] * d_v[0]) - (d_tx[0][1] * d_v[1]);
    let t = (-d_tx[1][0] * d_v[0]) + (d_tx[0][0] * d_v[1]);

    // Assumed unusable until the magnitudes prove otherwise.
    info.group_with_any = true;
    if signed_area_double > 0. {
        info.orientation_preserving = true;
    }
    if !not_zero(area_double) {
        return;
    }

    // Multiplying by the sign, rather than negating conditionally, matches
    // the reference's NaN bits.
    let sign = if info.orientation_preserving { 1. } else { -1. };
    info.tangent = RawTangentSpace {
        s: s.normalized_or_zero() * sign,
        t: t.normalized_or_zero() * sign,
        s_magnitude: s.length() / area_double,
        t_magnitude: t.length() / area_double,
    };
    if not_zero(info.tangent.s_magnitude) && not_zero(info.tangent.t_magnitude) {
        info.group_with_any = false;
    }
}

/// Forces the two triangles of an otherwise healthy quad to one orientation:
/// the one with the larger texture area wins, unless the other's tangent is
/// unusable. Triangles that disagree mean the quad is very badly mapped.
fn match_quad_orientation(context: &impl Geometry, triangles: &mut FaceTriangles) {
    let [Some(a), Some(b)] = triangles else {
        return;
    };
    if a.is_degenerate || b.is_degenerate || a.orientation_preserving == b.orientation_preserving {
        return;
    }
    if b.group_with_any || texture_area(context, a) >= texture_area(context, b) {
        b.orientation_preserving = a.orientation_preserving;
    } else {
        a.orientation_preserving = b.orientation_preserving;
    }
}

/// Twice the triangle's area in texture space.
fn texture_area(context: &impl Geometry, info: &TriangleInfo) -> f32 {
    let tx = info
        .vertex_indices()
        .map(|vertex| context.tex_coord(info.original_face_index, vertex as usize));
    let d_tx = [1, 2].map(|corner| [0, 1].map(|axis| tx[corner][axis] - tx[0][axis]));
    let signed_area_double = d_tx[0][0] * d_tx[1][1] - d_tx[0][1] * d_tx[1][0];
    signed_area_double.abs()
}

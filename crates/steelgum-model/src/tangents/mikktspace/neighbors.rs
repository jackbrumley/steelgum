//! Finds each triangle's neighbour across each of its edges.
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

use super::{Broken, edge_sort::sort_edges, face_vertex::FaceVertex, triangles::TriangleInfo};

/// One triangle edge, with its welded corners in ascending order. The field
/// order is the sort order.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Edge {
    pub(super) i0: FaceVertex,
    pub(super) i1: FaceVertex,
    pub(super) f: usize,
}

/// Populates [`face_neighbors`](TriangleInfo::face_neighbors) from matching
/// edges.
pub(super) fn build_neighbors(
    triangles: &mut [TriangleInfo],
    vertices: &[FaceVertex],
) -> Result<(), Broken> {
    let (vertices, _) = vertices.split_at(triangles.len() * 3);

    let mut edges = vertices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(f, corners)| {
            corners
                .iter()
                .zip(corners.iter().cycle().skip(1))
                .take(3)
                .map(move |(a, b)| Edge {
                    i0: *a.min(b),
                    i1: *a.max(b),
                    f,
                })
        })
        .collect::<Vec<_>>();

    // Sort over all edges by i0, i1, then f. This is the costly step.
    sort_edges(&mut edges)?;

    // Pair up adjacent triangles.
    for (index, a) in edges.iter().enumerate() {
        let (n_a, (i0_a, i1_a)) = edge_of(&vertices[a.f * 3..][..3], a.i0, a.i1)?;

        if triangles[a.f].face_neighbors[n_a].is_some() {
            continue;
        }

        let mut found = None;
        // Where `edges` is sorted incorrectly, faces with the largest `i0`
        // may miss a neighbour, as in the reference.
        for b in edges
            .iter()
            .skip(index + 1)
            .take_while(|b| (a.i0, a.i1) == (b.i0, b.i1))
        {
            // The neighbour runs the shared edge the other way.
            let (n_b, (i1_b, i0_b)) = edge_of(&vertices[b.f * 3..][..3], b.i0, b.i1)?;
            let unassigned_b = triangles[b.f].face_neighbors[n_b].is_none();
            if (i0_a, i1_a) == (i0_b, i1_b) && unassigned_b {
                found = Some((b, n_b));
                break;
            }
        }

        let Some((b, n_b)) = found else {
            continue;
        };

        triangles[a.f].face_neighbors[n_a] = Some(b.f);
        triangles[b.f].face_neighbors[n_b] = Some(a.f);
    }
    Ok(())
}

/// The position of the edge `(i0, i1)` within the triangle `corners`, with
/// `i0` and `i1` in the order the triangle stores them.
fn edge_of(
    corners: &[FaceVertex],
    i0: FaceVertex,
    i1: FaceVertex,
) -> Result<(usize, (FaceVertex, FaceVertex)), Broken> {
    let iter = corners.iter().copied();
    iter.clone()
        .zip(iter.cycle().skip(1))
        .enumerate()
        .find(|&(_, (a, b))| (a.min(b), a.max(b)) == (i0.min(i1), i0.max(i1)))
        .ok_or(Broken::new(
            "an edge is missing from the triangle it was built from",
        ))
}

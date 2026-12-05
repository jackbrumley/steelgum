//! Groups the triangles around each welded vertex that share an orientation
//! and are connected through shared edges (the four rules of the reference).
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

use super::{Broken, face_vertex::FaceVertex, triangles::TriangleInfo};

#[derive(Clone)]
pub(super) struct Group {
    pub(super) id: usize,
    pub(super) face_indices: Vec<usize>,
    pub(super) vertex_representative: FaceVertex,
    pub(super) orientation_preserving: bool,
}

/// Builds the groups by connectivity, assigning every vertex of every usable
/// triangle to one.
pub(super) fn build_groups(
    triangle_infos: &mut [TriangleInfo],
    triangle_vertices: &[FaceVertex],
) -> Result<Vec<Group>, Broken> {
    let (triangle_vertices, _) = triangle_vertices.split_at(triangle_infos.len() * 3);

    let mut groups = Vec::new();
    for (f, corners) in triangle_vertices.as_chunks::<3>().0.iter().enumerate() {
        for (i, &vertex_representative) in corners.iter().enumerate() {
            let info = &mut triangle_infos[f];
            if info.group_with_any || info.assigned_group[i].is_some() {
                continue;
            }

            let orientation_preserving = info.orientation_preserving;
            let mut group = Group {
                id: groups.len(),
                vertex_representative,
                orientation_preserving,
                face_indices: vec![f],
            };
            info.assigned_group[i] = Some(group.id);

            // The two edges that meet at corner `i`.
            let neighbors = [2, 0]
                .map(|turn| (i + turn) % 3)
                .map(|edge| info.face_neighbors[edge]);
            for neighbor in neighbors.into_iter().flatten() {
                let joined =
                    assign_to_group(triangle_vertices, triangle_infos, neighbor, &mut group)?;
                debug_assert!(
                    joined
                        || orientation_preserving
                            != triangle_infos[neighbor].orientation_preserving
                );
            }

            groups.push(group);
        }
    }
    Ok(groups)
}

/// Adds the triangle and, through it, its neighbours around the group's
/// vertex to `group`. Returns whether the triangle is in the group.
fn assign_to_group(
    triangle_vertices: &[FaceVertex],
    triangle_infos: &mut [TriangleInfo],
    triangle_index: usize,
    group: &mut Group,
) -> Result<bool, Broken> {
    let info = &mut triangle_infos[triangle_index];

    let i = triangle_vertices[triangle_index * 3..][..3]
        .iter()
        .position(|&vertex| vertex == group.vertex_representative)
        .ok_or(Broken::new(
            "a neighbour across an edge at the group's vertex lacks that vertex",
        ))?;

    if let Some(id) = info.assigned_group[i] {
        return Ok(id == group.id);
    }

    if info.group_with_any && info.assigned_group.iter().all(Option::is_none) {
        // The first group to reach a group-with-anything triangle decides
        // its orientation. This is the only order dependency in the
        // algorithm.
        info.orientation_preserving = group.orientation_preserving;
    }

    if info.orientation_preserving != group.orientation_preserving {
        return Ok(false);
    }

    group.face_indices.push(triangle_index);
    info.assigned_group[i] = Some(group.id);

    let neighbors = [2, 0]
        .map(|turn| (i + turn) % 3)
        .map(|edge| info.face_neighbors[edge]);
    for neighbor in neighbors.into_iter().flatten() {
        assign_to_group(triangle_vertices, triangle_infos, neighbor, group)?;
    }

    Ok(true)
}

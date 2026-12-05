//! One tangent space per face corner: each group is split into subgroups
//! whose tangents agree, each subgroup's tangent space is the angle-weighted
//! average of its triangles, and degenerate triangles borrow from healthy
//! neighbours.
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

use super::{
    Broken, Geometry,
    face_vertex::FaceVertex,
    groups::{Group, build_groups},
    neighbors::build_neighbors,
    normal_of, position_of,
    raw_tangent_space::RawTangentSpace,
    triangles::TriangleInfo,
    vector::{Vec3, angle_from_cosine},
};

#[derive(Clone, Copy)]
pub(super) struct VertexTangentSpace {
    pub(super) value: RawTangentSpace,
    /// This value has already been combined with another. Only quads combine,
    /// one value from each of their triangles.
    is_combined: bool,
    pub(super) orientation_preserving: bool,
}

/// What every step reads: the geometry, the usable triangles, the welded
/// corner list and the grouping threshold.
struct Inputs<'a, G: Geometry> {
    context: &'a G,
    triangle_infos: &'a [TriangleInfo],
    triangle_vertices: &'a [FaceVertex],
    linear_threshold: f32,
}

/// A set of a group's triangles whose tangents agree, and their tangent space.
struct Subgroup {
    members: Vec<usize>,
    tangent_space: RawTangentSpace,
}

/// The tangent space of every face corner, in face order. `None` where the
/// algorithm finds none, typically a degenerate face with no healthy
/// neighbour.
pub(super) fn generate_tangent_spaces(
    triangles_good: &mut [TriangleInfo],
    triangles_degenerate: &[TriangleInfo],
    triangle_vertices: &[FaceVertex],
    linear_threshold: f32,
    context: &impl Geometry,
) -> Result<Vec<Option<VertexTangentSpace>>, Broken> {
    let tangent_spaces_total = triangles_good
        .last()
        .into_iter()
        .chain(triangles_degenerate.last())
        .max_by_key(|info| info.tangent_spaces_offset)
        .map_or(0, |info| {
            info.tangent_spaces_offset + context.num_vertices_of_face(info.original_face_index)
        });

    build_neighbors(triangles_good, triangle_vertices)?;
    let groups = build_groups(triangles_good, triangle_vertices)?;

    let mut tangent_spaces = vec![None; tangent_spaces_total];
    // Without a group there is nothing for degenerate triangles to borrow.
    if groups.is_empty() {
        return Ok(tangent_spaces);
    }

    let inputs = Inputs {
        context,
        triangle_infos: triangles_good,
        triangle_vertices,
        linear_threshold,
    };
    for (g, group) in groups.iter().enumerate() {
        let mut subgroups = Vec::new();
        for &f in &group.face_indices {
            write_corner(&inputs, &mut tangent_spaces, &mut subgroups, g, group, f)?;
        }
    }

    copy_to_degenerate_triangles(&mut tangent_spaces, &inputs, triangles_degenerate);
    copy_to_partially_degenerate_quads(&mut tangent_spaces, inputs.triangle_infos, context)?;
    Ok(tangent_spaces)
}

/// Writes the tangent space of triangle `f`'s corner at the group's vertex,
/// from the subgroup of triangles whose tangents agree with `f`'s.
fn write_corner<G: Geometry>(
    inputs: &Inputs<'_, G>,
    tangent_spaces: &mut [Option<VertexTangentSpace>],
    subgroups: &mut Vec<Subgroup>,
    g: usize,
    group: &Group,
    f: usize,
) -> Result<(), Broken> {
    let a = &inputs.triangle_infos[f];
    let index = a
        .assigned_group
        .iter()
        .position(|assigned| assigned == &Some(g))
        .ok_or(Broken::new(
            "a triangle in a group has no corner assigned to it",
        ))?;

    let vertex_index = inputs.triangle_vertices[f * 3 + index];
    debug_assert!(vertex_index == group.vertex_representative);

    let mut members = subgroup_members(inputs, group, a, normal_of(inputs.context, vertex_index));
    members.sort_unstable();

    let l = match subgroups
        .iter()
        .position(|subgroup| subgroup.members == members)
    {
        Some(l) => l,
        None => {
            let tangent_space =
                evaluate_tangent_space(inputs, &members, group.vertex_representative)?;
            subgroups.push(Subgroup {
                members,
                tangent_space,
            });
            subgroups.len() - 1
        }
    };

    debug_assert!(a.orientation_preserving == group.orientation_preserving);
    let slot = &mut tangent_spaces[a.tangent_spaces_offset + a.vertex_indices()[index] as usize];
    let value = subgroups[l].tangent_space;
    *slot = Some(match slot {
        Some(existing) => {
            debug_assert!(!existing.is_combined);
            VertexTangentSpace {
                value: existing.value.combine(value),
                is_combined: true,
                orientation_preserving: group.orientation_preserving,
            }
        }
        None => VertexTangentSpace {
            value,
            is_combined: false,
            orientation_preserving: group.orientation_preserving,
        },
    });
    Ok(())
}

/// The group's triangles whose tangents, projected onto the plane of the
/// normal `n`, are within the threshold of triangle `a`'s. Triangles of the
/// same quad, and triangles whose tangent is unusable, always join.
fn subgroup_members<G: Geometry>(
    inputs: &Inputs<'_, G>,
    group: &Group,
    a: &TriangleInfo,
    n: Vec3,
) -> Vec<usize> {
    let s_a = a.tangent.s.projected_off(n).normalized_or_zero();
    let t_a = a.tangent.t.projected_off(n).normalized_or_zero();
    group
        .face_indices
        .iter()
        .copied()
        .filter(|&t| {
            let b = &inputs.triangle_infos[t];
            let s_b = b.tangent.s.projected_off(n).normalized_or_zero();
            let t_b = b.tangent.t.projected_off(n).normalized_or_zero();
            let meets_threshold =
                s_a.dot(s_b) > inputs.linear_threshold && t_a.dot(t_b) > inputs.linear_threshold;
            let any = a.group_with_any || b.group_with_any;
            let same_original_face = a.original_face_index == b.original_face_index;
            any || same_original_face || meets_threshold
        })
        .collect()
}

/// The subgroup's tangent space at its vertex: each usable triangle's
/// projected tangent, weighted by the triangle's angle at that vertex.
fn evaluate_tangent_space<G: Geometry>(
    inputs: &Inputs<'_, G>,
    face_indices: &[usize],
    vertex_representative: FaceVertex,
) -> Result<RawTangentSpace, Broken> {
    let mut angle_sum = 0.;
    let mut result = RawTangentSpace::ZERO;
    for &f in face_indices {
        let info = &inputs.triangle_infos[f];
        if info.group_with_any {
            continue;
        }
        let corners = &inputs.triangle_vertices[3 * f..][..3];
        let i = (0..=2)
            .find(|&i| corners[i] == vertex_representative)
            .ok_or(Broken::new(
                "a triangle in a subgroup lacks the group's vertex",
            ))?;

        let n = normal_of(inputs.context, corners[i]);
        let p = [1, 0, 2]
            .map(|turn| (i + turn) % 3)
            .map(|corner| position_of(inputs.context, corners[corner]));
        let v = [p[0] - p[1], p[2] - p[1]].map(|edge| edge.projected_off(n).normalized_or_zero());

        // Weight by the angle between the two edges at the vertex.
        let angle = angle_from_cosine(v[0].dot(v[1]).clamp(-1., 1.));

        let t = [info.tangent.s, info.tangent.t]
            .map(|tangent| angle * tangent.projected_off(n).normalized_or_zero());
        result.s = result.s + t[0];
        result.t = result.t + t[1];
        result.s_magnitude += angle * info.tangent.s_magnitude;
        result.t_magnitude += angle * info.tangent.t_magnitude;
        angle_sum += angle;
    }

    result.s.normalize_or_zero();
    result.t.normalize_or_zero();
    if angle_sum > 0. {
        result.s_magnitude /= angle_sum;
        result.t_magnitude /= angle_sum;
    }
    Ok(result)
}

/// Gives each corner of a degenerate triangle the tangent space of the first
/// healthy triangle corner welded to it. The search is quadratic, as in the
/// reference.
fn copy_to_degenerate_triangles<G: Geometry>(
    tangent_spaces: &mut [Option<VertexTangentSpace>],
    inputs: &Inputs<'_, G>,
    triangles_degenerate: &[TriangleInfo],
) {
    let triangles_good = inputs.triangle_infos;
    let (vertices_good, vertices_degenerate) =
        inputs.triangle_vertices.split_at(triangles_good.len() * 3);

    for (a, corners) in triangles_degenerate
        .iter()
        .zip(vertices_degenerate.as_chunks::<3>().0.iter())
    {
        // A quad with one healthy triangle is handled separately.
        if a.quad_with_one_degenerate_triangle {
            continue;
        }
        for (i, corner) in corners.iter().enumerate() {
            let found = triangles_good
                .iter()
                .zip(vertices_good.as_chunks::<3>().0.iter())
                .find_map(|(b, corners_b)| {
                    corners_b
                        .iter()
                        .position(|corner_b| corner_b == corner)
                        .map(|j| (b, j))
                });
            if let Some((b, j)) = found {
                let destination = a.tangent_spaces_offset + a.vertex_indices()[i] as usize;
                let source = b.tangent_spaces_offset + b.vertex_indices()[j] as usize;
                tangent_spaces[destination] = tangent_spaces[source];
            }
        }
    }
}

/// In a quad with one degenerate triangle, the vertex the healthy triangle
/// leaves out copies the tangent space of the healthy corner at the same
/// position.
fn copy_to_partially_degenerate_quads(
    tangent_spaces: &mut [Option<VertexTangentSpace>],
    triangle_infos: &[TriangleInfo],
    context: &impl Geometry,
) -> Result<(), Broken> {
    for info in triangle_infos
        .iter()
        .filter(|info| info.quad_with_one_degenerate_triangle)
    {
        let missing = info
            .missing_vertex
            .ok_or(Broken::new("a triangle of a quad leaves no vertex out"))?
            as usize;
        let face = info.original_face_index;
        let missing_position = context.position(face, missing);
        let source = info
            .vertex_indices()
            .iter()
            .map(|&vertex| vertex as usize)
            .find(|&vertex| context.position(face, vertex) == missing_position)
            .ok_or(Broken::new(
                "the degenerate triangle's extra vertex matches no healthy corner",
            ))?;
        let offset = info.tangent_spaces_offset;
        tangent_spaces[missing + offset] = tangent_spaces[source + offset];
    }
    Ok(())
}

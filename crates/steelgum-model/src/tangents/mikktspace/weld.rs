//! Welds face corners with identical position, normal and texture
//! coordinate into one vertex, as the reference does (including its choice
//! of which corner represents the weld).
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
    Geometry, face_vertex::FaceVertex, normal_of, position_of, tex_coord_of, vector::Vec3,
};

#[derive(Clone, Copy)]
struct TemporaryVertex {
    position: Vec3,
    original_index: usize,
    bucket: u16,
}

/// Replaces each corner in `triangle_vertices` with the first identical
/// corner, by position, normal and texture coordinate.
pub(super) fn weld_vertices(context: &impl Geometry, triangle_vertices: &mut [FaceVertex]) {
    let positions = triangle_vertices
        .iter()
        .map(|&corner| position_of(context, corner));
    // No bounding box means no vertices to weld.
    let Some((min, max)) = bounds(positions) else {
        return;
    };

    let d = max - min;
    let axis = longest_axis(d);

    let mut temporary_vertices = triangle_vertices
        .iter()
        .map(|&corner| position_of(context, corner))
        .enumerate()
        .map(|(index, position)| TemporaryVertex {
            bucket: {
                const GROUPS: u16 = 2048;
                let t = (position[axis] - min[axis]) / d[axis];
                let group = (f32::from(GROUPS) * t.clamp(0., 1.)) as u16;
                group.clamp(0, GROUPS - 1)
            },
            position,
            original_index: index,
        })
        .collect::<Vec<_>>();

    temporary_vertices.sort_by_key(|vertex| vertex.bucket);

    for bucket in temporary_vertices.chunk_by_mut(|a, b| a.bucket == b.bucket) {
        merge_vertices(context, triangle_vertices, bucket);
    }
}

/// The smallest and largest value on each axis, or `None` for no positions.
fn bounds(positions: impl Iterator<Item = Vec3>) -> Option<(Vec3, Vec3)> {
    positions.fold(None, |state, v| {
        let (mut min, mut max) = state.unwrap_or((v, v));
        for axis in 0..3 {
            min[axis] = min[axis].min(v[axis]);
            max[axis] = max[axis].max(v[axis]);
        }
        Some((min, max))
    })
}

/// The axis the extent `d` is longest on, preferring y, then z, then x.
fn longest_axis(d: Vec3) -> usize {
    if d.y > d.x && d.y > d.z {
        1
    } else if d.z > d.x {
        2
    } else {
        0
    }
}

/// Splits `buffer` in half along its longest axis until a half cannot be
/// split, then welds identical vertices within it.
fn merge_vertices(
    context: &impl Geometry,
    vertices: &mut [FaceVertex],
    buffer: &mut [TemporaryVertex],
) {
    // A single element (or none) is already merged.
    if buffer.len() < 2 {
        return;
    }
    let Some((min, max)) = bounds(buffer.iter().map(|vertex| vertex.position)) else {
        return;
    };

    let axis = longest_axis(max - min);
    let separation = 0.5 * (max[axis] + min[axis]);

    // Stop if all vertices are NaNs.
    if !separation.is_finite() {
        return;
    }

    // Weld once the separation is no longer strictly between the extremes.
    if !(min[axis] < separation && separation < max[axis]) {
        weld_bucket(context, vertices, buffer);
        return;
    }

    let partition = partition_at(buffer, axis, separation);
    let (lesser, greater) = buffer.split_at_mut(partition);
    merge_vertices(context, vertices, lesser);
    merge_vertices(context, vertices, greater);
}

/// Points each vertex in `buffer` at the first earlier vertex identical to it.
fn weld_bucket(context: &impl Geometry, vertices: &mut [FaceVertex], buffer: &[TemporaryVertex]) {
    for (l, v_a) in buffer.iter().enumerate() {
        let i = v_a.original_index;
        let index = vertices[i];
        let a = (
            v_a.position,
            normal_of(context, index),
            tex_coord_of(context, index),
        );

        let j = buffer.iter().take(l).find_map(|v_b| {
            let j = v_b.original_index;
            let index = vertices[j];
            let b = (
                v_b.position,
                normal_of(context, index),
                tex_coord_of(context, index),
            );
            (a == b).then_some(j)
        });

        if let Some(j) = j {
            vertices[i] = vertices[j];
        }
    }
}

/// Swaps vertices below `separation` on `axis` ahead of the rest, in the
/// reference's pairwise order, and returns where the upper part starts.
fn partition_at(buffer: &mut [TemporaryVertex], axis: usize, separation: f32) -> usize {
    let mut unsorted = 0..buffer.len();
    while unsorted.len() >= 2 {
        let a = unsorted.find(|&i| buffer[i].position[axis] >= separation);
        let b = (&mut unsorted)
            .rev()
            .find(|&i| buffer[i].position[axis] < separation);

        unsorted = match (a, b) {
            (Some(a), Some(b)) => {
                buffer.swap(a, b);
                (a + 1)..b
            }
            (None, Some(b)) => unsorted.start..(b + 1),
            (Some(a), None) => a..(a + 1),
            (None, None) => unsorted,
        };
    }

    // Swapping works on pairs, so one entry may be left unsorted.
    if !unsorted.is_empty() && buffer[unsorted.start].position[axis] < separation {
        unsorted.start + 1
    } else {
        unsorted.start
    }
}

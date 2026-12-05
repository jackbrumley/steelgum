//! The reference implementation's edge sort, reproduced with its off-by-one
//! so that neighbouring faces group exactly as they do there.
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

use super::{Broken, neighbors::Edge};

/// Sorts [`Edge`]s while preserving an off-by-one error in the original C
/// implementation. The observable effect is that `edges` end up _mostly_
/// sorted, depending on the largest value of [`i0`](Edge::i0):
///
/// 1. The list is quick-sorted by [`i0`](Edge::i0) with an _unstable_
///    implementation.
/// 2. All edges with an [`i0`](Edge::i0) _not_ equal to the largest are sorted
///    correctly, as `[Edge]::sort` would.
/// 3. All edges with [`i0`](Edge::i0) equal to the largest are sorted into a
///    deterministic but incoherent order.
pub(super) fn sort_edges(edges: &mut [Edge]) -> Result<(), Broken> {
    // This first sort is valid, but it must be this unstable quick sort: the
    // order it leaves equal keys in decides the result of the steps below.
    quick_sort_by_key_with_seed(edges, |edge| edge.i0, SORT_SEED)?;

    // The C implementation sorts the last run of equal `i0` incorrectly.
    let last_run_length = edges
        .chunk_by(|a, b| a.i0 == b.i0)
        .next_back()
        .map_or(edges.len(), <[_]>::len);

    // `good` can be sorted correctly; `bad` must be sorted as the C code does.
    let (good, bad) = edges.split_at_mut(edges.len() - last_run_length);

    // These are `Eq` values, so an unstable sort gives one answer.
    good.sort_unstable();

    // The off-by-one is the `skip(1)`: the C code never sorts the last run.
    for run in bad
        // Within `bad`, all `i0` values are identical.
        .chunk_by_mut(|a, b| a.i1 == b.i1)
        .rev()
        .skip(1)
    {
        quick_sort_by_key_with_seed(run, |edge| edge.f, SORT_SEED)?;
    }
    Ok(())
}

/// A valid quick sort. It is unstable and the caller uses it across several
/// fields, so the order it leaves the buffer in is part of the reference's
/// output and must be reproduced exactly.
fn quick_sort_by_key_with_seed<T, K: Ord>(
    buffer: &mut [T],
    key: fn(&T) -> K,
    seed: u32,
) -> Result<(), Broken> {
    if buffer.len() <= 2 {
        buffer.sort_unstable_by_key(key);
        return Ok(());
    }

    let seed = {
        let shift = seed & 31;
        let rotated = seed.wrapping_shl(shift) | seed.wrapping_shr(32_u32.wrapping_sub(shift));
        seed.wrapping_add(rotated).wrapping_add(3)
    };

    let pivot_index = seed.wrapping_rem(buffer.len() as u32) as usize;
    let pivot = key(&buffer[pivot_index]);

    let (mut left, mut right) = (0, buffer.len().saturating_sub(1));
    while left <= right {
        left = (left..buffer.len())
            .find(|&index| key(&buffer[index]) >= pivot)
            .ok_or(Broken::new(
                "no key at or above the pivot stopped the scan from the left",
            ))?;
        right = (0..=right)
            .rev()
            .find(|&index| key(&buffer[index]) <= pivot)
            .ok_or(Broken::new(
                "no key at or below the pivot stopped the scan from the right",
            ))?;

        if left <= right {
            buffer.swap(left, right);
            left = left.saturating_add(1);
            right = right.saturating_sub(1);
        }
    }

    debug_assert!(right < left);

    let (lesser, rest) = buffer.split_at_mut(right + 1);
    let (_sorted, greater) = rest.split_at_mut(left - lesser.len());

    quick_sort_by_key_with_seed(lesser, key, seed)?;
    quick_sort_by_key_with_seed(greater, key, seed)
}

const SORT_SEED: u32 = 39871946;

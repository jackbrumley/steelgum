//! A tangent and bitangent direction with their magnitudes, before a vertex
//! is assigned its final orientation.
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

use super::vector::Vec3;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct RawTangentSpace {
    /// Normalized first order face derivative.
    pub(super) s: Vec3,
    /// Normalized first order face derivative.
    pub(super) t: Vec3,
    /// Original magnitude of [`s`](RawTangentSpace::s).
    pub(super) s_magnitude: f32,
    /// Original magnitude of [`t`](RawTangentSpace::t).
    pub(super) t_magnitude: f32,
}

impl RawTangentSpace {
    pub(super) const ZERO: Self = Self {
        s: Vec3::ZERO,
        t: Vec3::ZERO,
        s_magnitude: 0.,
        t_magnitude: 0.,
    };

    /// Combines two values much like averaging them, but with directions and
    /// magnitudes combined separately: if `self.s` is `a` and `rhs.s` is `-a`,
    /// the directions cancel to zero rather than averaging to `a`.
    pub(super) fn combine(self, rhs: Self) -> Self {
        // Averaging two equal values would still move them by rounding, which
        // splits tangent spaces later on, so equal values return unchanged.
        if self == rhs {
            self
        } else {
            RawTangentSpace {
                s_magnitude: 0.5 * (self.s_magnitude + rhs.s_magnitude),
                t_magnitude: 0.5 * (self.t_magnitude + rhs.t_magnitude),
                s: (self.s + rhs.s).normalized_or_zero(),
                t: (self.t + rhs.t).normalized_or_zero(),
            }
        }
    }
}

//! The index of one corner of one face, packed as MikkTSpace packs it.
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

/// New-type index for a particular vertex on a particular face.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct FaceVertex(usize);

impl FaceVertex {
    /// A face and one of its (at most four) corners. The face index loses its
    /// top two bits, which no mesh that fits in memory uses.
    pub(super) const fn new(face: usize, vertex: u8) -> Self {
        debug_assert!(vertex <= 3);
        debug_assert!(face <= (usize::MAX >> 2));

        let value = Self((face << 2) | ((vertex & 0x3) as usize));

        debug_assert!(value.face() == face);
        debug_assert!(value.vertex() == vertex);

        value
    }

    pub(super) const fn face(self) -> usize {
        self.0 >> 2
    }

    pub(super) const fn vertex(self) -> u8 {
        (self.0 & 0x3) as u8
    }
}

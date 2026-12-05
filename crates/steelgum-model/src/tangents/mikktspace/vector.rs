//! The three-component vector MikkTSpace computes with, in plain `f32`
//! arithmetic so every operation rounds as the reference C code does.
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

use std::ops::{Add, Index, IndexMut, Mul, Sub};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Vec3 {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) z: f32,
}

impl From<[f32; 3]> for Vec3 {
    fn from([x, y, z]: [f32; 3]) -> Self {
        Self { x, y, z }
    }
}

impl Vec3 {
    pub(super) const ZERO: Vec3 = Vec3 {
        x: 0.,
        y: 0.,
        z: 0.,
    };

    pub(super) fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    pub(super) fn normalize_or_zero(&mut self) {
        if not_zero(self.x) || not_zero(self.y) || not_zero(self.z) {
            *self = *self * self.length().recip();
        }
    }

    pub(super) fn normalized_or_zero(mut self) -> Self {
        self.normalize_or_zero();
        self
    }

    pub(super) fn length_squared(self) -> f32 {
        self.dot(self)
    }

    pub(super) fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    /// This vector with its component along the unit vector `normal` removed.
    pub(super) fn projected_off(self, normal: Vec3) -> Vec3 {
        self - (normal.dot(self) * normal)
    }
}

impl Index<usize> for Vec3 {
    type Output = f32;

    fn index(&self, axis: usize) -> &Self::Output {
        match axis {
            0 => &self.x,
            1 => &self.y,
            2 => &self.z,
            _ => panic!("a 3D vector has no axis {axis}"),
        }
    }
}

impl IndexMut<usize> for Vec3 {
    fn index_mut(&mut self, axis: usize) -> &mut Self::Output {
        match axis {
            0 => &mut self.x,
            1 => &mut self.y,
            2 => &mut self.z,
            _ => panic!("a 3D vector has no axis {axis}"),
        }
    }
}

impl Add for Vec3 {
    type Output = Vec3;

    fn add(self, rhs: Self) -> Self::Output {
        Vec3 {
            x: self.x + rhs.x,
            y: self.y + rhs.y,
            z: self.z + rhs.z,
        }
    }
}

impl Sub for Vec3 {
    type Output = Vec3;

    fn sub(self, rhs: Self) -> Self::Output {
        Vec3 {
            x: self.x - rhs.x,
            y: self.y - rhs.y,
            z: self.z - rhs.z,
        }
    }
}

impl Mul<f32> for Vec3 {
    type Output = Vec3;

    fn mul(self, rhs: f32) -> Self::Output {
        Vec3 {
            x: rhs * self.x,
            y: rhs * self.y,
            z: rhs * self.z,
        }
    }
}

impl Mul<Vec3> for f32 {
    type Output = Vec3;

    fn mul(self, rhs: Vec3) -> Self::Output {
        rhs * self
    }
}

/// The angle between two unit vectors from their cosine. The reference takes
/// `acos` in `f64` and rounds to `f32`; doing the same keeps the output
/// bit-identical.
pub(super) fn angle_from_cosine(cosine: f32) -> f32 {
    f64::from(cosine).acos() as f32
}

/// Whether `value` is larger in magnitude than the smallest normal `f32`.
pub(super) fn not_zero(value: f32) -> bool {
    value.abs() > f32::MIN_POSITIVE
}

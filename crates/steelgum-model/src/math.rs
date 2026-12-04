//! Small geometry helpers shared by inspection, posing and clearance.

use glam::Vec3;
use serde::Serialize;

/// An axis-aligned box in model or world space, reported with its centre and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    pub const EMPTY: Self = Self {
        min: Vec3::INFINITY,
        max: Vec3::NEG_INFINITY,
    };

    pub fn of(points: impl IntoIterator<Item = Vec3>) -> Self {
        let mut aabb = Self::EMPTY;
        for point in points {
            aabb.include(point);
        }
        aabb
    }

    pub fn include(&mut self, point: Vec3) {
        self.min = self.min.min(point);
        self.max = self.max.max(point);
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }

    pub fn is_empty(&self) -> bool {
        !(self.min.is_finite() && self.max.is_finite())
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }
}

impl Serialize for Aabb {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.is_empty() {
            return serializer.serialize_none();
        }
        serde_json::json!({
            "min": rounded(self.min),
            "max": rounded(self.max),
            "center": rounded(self.center()),
            "size": rounded(self.size()),
        })
        .serialize(serializer)
    }
}

/// Round to a tenth of a millimetre so reports stay short and stable.
/// Reports carry `f64` so JSON shows the rounded decimal, not a widened `f32`.
pub fn rounded(point: Vec3) -> [f64; 3] {
    point.to_array().map(round)
}

pub fn round(value: f32) -> f64 {
    (f64::from(value) * 10_000.).round() / 10_000.
}

/// Area-weighted vertex normals for a triangle list.
pub fn vertex_normals(positions: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
    let mut normals = vec![Vec3::ZERO; positions.len()];
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = [0, 1, 2].map(|corner| triangle[corner] as usize);
        let face = (positions[b] - positions[a]).cross(positions[c] - positions[a]);
        for vertex in [a, b, c] {
            normals[vertex] += face;
        }
    }
    normals
        .into_iter()
        .map(|normal| normal.try_normalize().unwrap_or(Vec3::Y))
        .collect()
}

/// The point of triangle `abc` closest to `p` (Ericson, Real-Time Collision Detection 5.1.5).
pub fn closest_on_triangle(p: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0. && d2 <= 0. {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0. && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0. && d1 >= 0. && d3 <= 0. {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0. && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0. && d2 >= 0. && d6 <= 0. {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0. && (d4 - d3) >= 0. && (d5 - d6) >= 0. {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denominator = 1. / (va + vb + vc);
    a + ab * (vb * denominator) + ac * (vc * denominator)
}

/// The eigenvector of a symmetric 4×4 matrix with the largest eigenvalue, by Jacobi rotations.
pub fn dominant_eigenvector(mut matrix: [[f64; 4]; 4]) -> [f64; 4] {
    let mut vectors = [[0.; 4]; 4];
    for (index, row) in vectors.iter_mut().enumerate() {
        row[index] = 1.;
    }
    for _ in 0..64 {
        let off: f64 = (0..4)
            .flat_map(|i| (0..4).filter(move |&j| j != i).map(move |j| (i, j)))
            .map(|(i, j)| matrix[i][j] * matrix[i][j])
            .sum();
        if off < 1e-22 {
            break;
        }
        for p in 0..3 {
            for q in p + 1..4 {
                if matrix[p][q].abs() < 1e-30 {
                    continue;
                }
                let theta = (matrix[q][q] - matrix[p][p]) / (2. * matrix[p][q]);
                // `signum` of 0 is 1, so equal diagonals rotate by 45°.
                let t = theta.signum() / (theta.abs() + (theta * theta + 1.).sqrt());
                let c = 1. / (t * t + 1.).sqrt();
                let s = t * c;
                for row in &mut matrix {
                    let (kp, kq) = (row[p], row[q]);
                    row[p] = c * kp - s * kq;
                    row[q] = s * kp + c * kq;
                }
                let (row_p, row_q) = (matrix[p], matrix[q]);
                for k in 0..4 {
                    matrix[p][k] = c * row_p[k] - s * row_q[k];
                    matrix[q][k] = s * row_p[k] + c * row_q[k];
                }
                for row in &mut vectors {
                    let (kp, kq) = (row[p], row[q]);
                    row[p] = c * kp - s * kq;
                    row[q] = s * kp + c * kq;
                }
            }
        }
    }
    let best = (0..4)
        .max_by(|&a, &b| matrix[a][a].total_cmp(&matrix[b][b]))
        .unwrap_or(0);
    std::array::from_fn(|row| vectors[row][best])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closest_points_cover_faces_edges_and_corners() {
        let [a, b, c] = [Vec3::ZERO, Vec3::X, Vec3::Y];
        assert_eq!(
            closest_on_triangle(Vec3::new(0.25, 0.25, 1.), a, b, c),
            Vec3::new(0.25, 0.25, 0.)
        );
        assert_eq!(closest_on_triangle(Vec3::new(-1., -1., 0.), a, b, c), a);
        assert_eq!(
            closest_on_triangle(Vec3::new(0.5, -1., 0.), a, b, c),
            Vec3::new(0.5, 0., 0.)
        );
        let hypotenuse = closest_on_triangle(Vec3::new(1., 1., 0.), a, b, c);
        assert!((hypotenuse - Vec3::new(0.5, 0.5, 0.)).length() < 1e-6);
    }

    #[test]
    fn finds_the_largest_eigenvector() {
        let matrix = [
            [2., 1., 0., 0.],
            [1., 2., 0., 0.],
            [0., 0., 1., 0.],
            [0., 0., 0., -4.],
        ];
        let vector = dominant_eigenvector(matrix);
        let half = std::f64::consts::FRAC_1_SQRT_2;
        assert!((vector[0].abs() - half).abs() < 1e-9 && (vector[1].abs() - half).abs() < 1e-9);
        assert!(vector[2].abs() < 1e-9 && vector[3].abs() < 1e-9);
    }
}

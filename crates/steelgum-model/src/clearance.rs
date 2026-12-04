//! How close one posed mesh comes to another, and where it passes through.
//!
//! Each vertex of the outer mesh, such as a layer worn over another asset,
//! is measured against the nearest triangle of the inner mesh. The distance is
//! signed by that triangle's facing: negative means the vertex is behind the
//! inner surface, so it pokes through. The sign is approximate where the
//! nearest point lies on a sharp edge. Nearest points on an open border,
//! such as the end of a tube, count as outside.

use std::collections::{BTreeMap, HashMap};

use glam::{IVec3, Vec3};
use serde::Serialize;

use crate::math::{closest_on_triangle, rounded};
use crate::skinning::PosedPart;

/// Grid cell size in metres; about the size of a body's triangles.
const CELL: f32 = 0.02;
/// Vertices farther than this from the inner mesh are not measured further.
pub const MAX_REACH: f32 = 0.25;
/// Joints listed in a report, worst first.
const MAX_JOINTS: usize = 12;

/// Triangles bucketed in a uniform grid for nearest-triangle queries.
pub struct Surface {
    triangles: Vec<[Vec3; 3]>,
    normals: Vec<Vec3>,
    /// Per triangle, whether edges ab, bc and ca lie on an open border.
    borders: Vec<[bool; 3]>,
    cells: HashMap<IVec3, Vec<u32>>,
}

impl Surface {
    pub fn new(parts: &[PosedPart]) -> Self {
        let mut triangles = Vec::new();
        for part in parts {
            for triangle in part.indices.chunks_exact(3) {
                triangles.push([0, 1, 2].map(|corner| part.positions[triangle[corner] as usize]));
            }
        }
        let normals = triangles
            .iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).normalize_or_zero())
            .collect();
        // Edges are matched by position, because meshes split vertices at seams.
        let key = |point: Vec3| (point * 100_000.).round().as_ivec3();
        let edge = |a: Vec3, b: Vec3| {
            let (a, b) = (key(a), key(b));
            if a.to_array() < b.to_array() {
                (a, b)
            } else {
                (b, a)
            }
        };
        let mut uses: HashMap<(IVec3, IVec3), u32> = HashMap::new();
        for [a, b, c] in &triangles {
            for (from, to) in [(a, b), (b, c), (c, a)] {
                *uses.entry(edge(*from, *to)).or_default() += 1;
            }
        }
        let borders = triangles
            .iter()
            .map(|[a, b, c]| {
                [(a, b), (b, c), (c, a)].map(|(from, to)| uses[&edge(*from, *to)] == 1)
            })
            .collect();
        let mut cells: HashMap<IVec3, Vec<u32>> = HashMap::new();
        for (index, [a, b, c]) in triangles.iter().enumerate() {
            let low = cell(a.min(*b).min(*c));
            let high = cell(a.max(*b).max(*c));
            for x in low.x..=high.x {
                for y in low.y..=high.y {
                    for z in low.z..=high.z {
                        cells
                            .entry(IVec3::new(x, y, z))
                            .or_default()
                            .push(index as u32);
                    }
                }
            }
        }
        Self {
            triangles,
            normals,
            borders,
            cells,
        }
    }

    /// The signed distance from `point` to the surface, or `None` beyond [`MAX_REACH`].
    pub fn signed_distance(&self, point: Vec3) -> Option<f32> {
        let mut reach = CELL;
        loop {
            let (low, high) = (cell(point - reach), cell(point + reach));
            let mut best: Option<(f32, usize, Vec3)> = None;
            for x in low.x..=high.x {
                for y in low.y..=high.y {
                    for z in low.z..=high.z {
                        let Some(found) = self.cells.get(&IVec3::new(x, y, z)) else {
                            continue;
                        };
                        for &index in found {
                            let [a, b, c] = self.triangles[index as usize];
                            let nearest = closest_on_triangle(point, a, b, c);
                            let distance = point.distance_squared(nearest);
                            if best.is_none_or(|(best, _, _)| distance < best) {
                                best = Some((distance, index as usize, nearest));
                            }
                        }
                    }
                }
            }
            // Every triangle within `reach` overlaps a searched cell, so a hit that close is final.
            if let Some((squared, index, nearest)) = best
                && squared.sqrt() <= reach
            {
                let distance = squared.sqrt();
                // Past an open border, such as a sleeve's cuff, a point is beside the
                // surface rather than behind it.
                let outside = self.on_border(index, nearest)
                    || (point - nearest).dot(self.normals[index]) >= 0.;
                return Some(if outside { distance } else { -distance });
            }
            if reach >= MAX_REACH {
                return None;
            }
            reach = (reach * 2.).min(MAX_REACH);
        }
    }
}

impl Surface {
    fn on_border(&self, index: usize, point: Vec3) -> bool {
        let [a, b, c] = self.triangles[index];
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .zip(self.borders[index])
            .any(|((from, to), border)| {
                border && point.distance(closest_on_segment(point, from, to)) < 1e-6
            })
    }
}

fn closest_on_segment(point: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    let along = to - from;
    let share = (point - from).dot(along) / along.length_squared().max(1e-12);
    from + along * share.clamp(0., 1.)
}

fn cell(point: Vec3) -> IVec3 {
    (point / CELL).floor().as_ivec3()
}

/// One outer mesh measured against one inner mesh.
#[derive(Clone, Debug, Serialize)]
pub struct Clearance {
    pub vertices: usize,
    /// The smallest signed distance in metres; negative passes through. `None`
    /// when no vertex comes within 0.25 m.
    pub min_distance: Option<f64>,
    /// Where `min_distance` occurs.
    pub closest: Option<Spot>,
    /// Vertices behind the inner surface.
    pub through: usize,
    /// Vertices in front of it but nearer than the requested gap.
    pub within_gap: usize,
    /// Joints with vertices through or within the gap, worst first.
    pub joints: Vec<JointClearance>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Spot {
    pub point: [f64; 3],
    pub joint: Option<String>,
    pub part: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct JointClearance {
    pub joint: String,
    pub min_distance: f64,
    pub through: usize,
    pub within_gap: usize,
}

/// Measure every vertex of `outer` against `inner`, counting those closer than `gap` metres.
pub fn measure(outer: &[PosedPart], inner: &Surface, gap: f32) -> Clearance {
    let mut report = Clearance {
        vertices: 0,
        min_distance: None,
        closest: None,
        through: 0,
        within_gap: 0,
        joints: Vec::new(),
    };
    let mut joints: BTreeMap<String, JointClearance> = BTreeMap::new();
    for part in outer {
        for (vertex, &point) in part.positions.iter().enumerate() {
            report.vertices += 1;
            let Some(distance) = inner.signed_distance(point) else {
                continue;
            };
            let distance = f64::from(distance);
            let joint = part.joint(vertex).map(str::to_owned);
            if report.min_distance.is_none_or(|best| distance < best) {
                report.min_distance = Some(distance);
                report.closest = Some(Spot {
                    point: rounded(point),
                    joint: joint.clone(),
                    part: part.label.clone(),
                });
            }
            let (through, within) = (distance < 0., (0. ..f64::from(gap)).contains(&distance));
            report.through += usize::from(through);
            report.within_gap += usize::from(within);
            if through || within {
                let name = joint.unwrap_or_else(|| "(none)".to_owned());
                let entry = joints.entry(name.clone()).or_insert(JointClearance {
                    joint: name,
                    min_distance: distance,
                    through: 0,
                    within_gap: 0,
                });
                entry.min_distance = entry.min_distance.min(distance);
                entry.through += usize::from(through);
                entry.within_gap += usize::from(within);
            }
        }
    }
    report.min_distance = report.min_distance.map(round_metres);
    let mut joints: Vec<JointClearance> = joints.into_values().collect();
    joints.sort_by(|a, b| a.min_distance.total_cmp(&b.min_distance));
    joints.truncate(MAX_JOINTS);
    for joint in &mut joints {
        joint.min_distance = round_metres(joint.min_distance);
    }
    report.joints = joints;
    report
}

/// Round to a tenth of a millimetre, as the other reports do.
fn round_metres(value: f64) -> f64 {
    (value * 10_000.).round() / 10_000.
}

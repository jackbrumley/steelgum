//! How close one posed mesh comes to another, and where it passes through.
//!
//! Each vertex of the outer mesh, such as a layer worn over another asset,
//! is measured against the nearest triangle of the inner mesh. The inner
//! mesh is split into shells, the pieces connected by shared edges. A shell
//! whose every edge joins exactly two triangles, wound in opposite
//! directions, is closed, so it has an inside: the distance is signed by the
//! nearest point's pseudo-normal, and negative means the vertex is inside,
//! so it pokes through. A closed shell wound inside out, with a negative
//! volume, is signed the other way.
//!
//! An open shell, such as a shirt or a helmet, has no inside. A vertex near
//! it takes the side of the nearest triangle's facing, but only within the
//! sign radius; past an open border, such as a sleeve's cuff, it is beside
//! the surface and counts as outside. Farther away the side means nothing,
//! so the distance is reported unsigned.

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
/// Near an open shell, a vertex takes the side of its facing within this many gaps.
const SIGN_RADIUS_GAPS: f32 = 3.;
/// The smallest sign radius, in metres, so a zero gap still signs touching vertices.
const MIN_SIGN_RADIUS: f32 = 0.005;
/// Nearest points this close, in metres, are the same point on an edge or a corner.
const TIE: f32 = 1e-6;

/// Triangles bucketed in a uniform grid for nearest-triangle queries.
pub struct Surface {
    triangles: Vec<[Vec3; 3]>,
    normals: Vec<Vec3>,
    /// Per triangle, whether edges ab, bc and ca lie on an open border.
    borders: Vec<[bool; 3]>,
    /// Per triangle, its shell's facing: 1 for a closed shell wound outward,
    /// −1 for one wound inside out, and 0 for an open shell.
    facing: Vec<f32>,
    /// Per triangle, the shell it belongs to.
    shell: Vec<u32>,
    shells: Shells,
    cells: HashMap<IVec3, Vec<u32>>,
}

/// How many shells the surface has, and how many of them are closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Shells {
    pub closed: usize,
    pub open: usize,
    /// Closed shells wound inside out, counted in `closed`.
    pub inside_out: usize,
}

/// One vertex measured against a surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// Metres; negative inside a closed shell or behind an open one nearby.
    pub distance: f32,
    /// The nearest shell is open and the vertex is beyond the sign radius,
    /// so `distance` is unsigned.
    pub unsigned: bool,
}

impl Surface {
    pub fn new(parts: &[PosedPart]) -> Self {
        let mut triangles = Vec::new();
        for part in parts {
            for triangle in part.indices.as_chunks::<3>().0 {
                triangles.push([0, 1, 2].map(|corner| part.positions[triangle[corner] as usize]));
            }
        }
        let normals = triangles
            .iter()
            .map(|[a, b, c]| (*b - *a).cross(*c - *a).normalize_or_zero())
            .collect();
        let edges: Vec<[(Edge, bool); 3]> = triangles
            .iter()
            .map(|[a, b, c]| [edge(*a, *b), edge(*b, *c), edge(*c, *a)])
            .collect();
        let mut uses: HashMap<Edge, Vec<(u32, bool)>> = HashMap::new();
        for (index, triangle) in edges.iter().enumerate() {
            for (edge, forward) in triangle {
                uses.entry(*edge)
                    .or_default()
                    .push((index as u32, *forward));
            }
        }
        let borders = edges
            .iter()
            .map(|triangle| triangle.map(|(edge, _)| uses[&edge].len() == 1))
            .collect();
        let (facing, shell, shells) = shells(&triangles, &uses);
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
            facing,
            shell,
            shells,
            cells,
        }
    }

    /// The surface's closed and open shells.
    pub fn shells(&self) -> Shells {
        self.shells
    }

    /// The distance from `point` to the surface, or `None` beyond [`MAX_REACH`].
    /// Near an open shell, only points within `sign_radius` are signed.
    pub fn distance(&self, point: Vec3, sign_radius: f32) -> Option<Measured> {
        let mut reach = CELL;
        loop {
            let (low, high) = (cell(point - reach), cell(point + reach));
            let mut found: Vec<(f32, usize, Vec3)> = Vec::new();
            for x in low.x..=high.x {
                for y in low.y..=high.y {
                    for z in low.z..=high.z {
                        let Some(indices) = self.cells.get(&IVec3::new(x, y, z)) else {
                            continue;
                        };
                        for &index in indices {
                            let [a, b, c] = self.triangles[index as usize];
                            let nearest = closest_on_triangle(point, a, b, c);
                            found.push((point.distance(nearest), index as usize, nearest));
                        }
                    }
                }
            }
            let best = found
                .iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|&(distance, _, nearest)| (distance, nearest));
            // Every triangle within `reach` overlaps a searched cell, so a hit that close is final.
            if let Some((distance, nearest)) = best
                && distance <= reach
            {
                // Triangles sharing the nearest point, at an edge or a corner, all shape its side.
                let ties: Vec<(usize, Vec3)> = found
                    .into_iter()
                    .filter(|(_, _, other)| other.distance(nearest) < TIE)
                    .map(|(_, index, other)| (index, other))
                    .collect();
                return Some(self.signed(point, distance, &ties, sign_radius));
            }
            if reach >= MAX_REACH {
                return None;
            }
            reach = (reach * 2.).min(MAX_REACH);
        }
    }

    /// Sign `distance` by the side of the nearest triangles `ties` that `point` is on.
    fn signed(
        &self,
        point: Vec3,
        distance: f32,
        ties: &[(usize, Vec3)],
        sign_radius: f32,
    ) -> Measured {
        let facing = self.facing[ties[0].0];
        let closed = facing != 0. && ties.iter().all(|&(index, _)| self.facing[index] == facing);
        if !closed && distance > sign_radius {
            return Measured {
                distance,
                unsigned: true,
            };
        }
        // Past an open border, such as a sleeve's cuff, a point is beside the
        // surface rather than behind it.
        let beside = !closed
            && ties
                .iter()
                .any(|&(index, nearest)| self.on_border(index, nearest));
        let side = (point - ties[0].1).dot(self.pseudo_normal(ties));
        let mut outside = beside || side * if closed { facing } else { 1. } >= 0.;
        if closed && !outside && distance > sign_radius {
            // Deep in a posed closed shell, a fold can turn the nearest face
            // away, so the winding number decides whether the point is inside.
            outside = self.winding(point, self.shell[ties[0].0]).abs() < 0.5;
        }
        Measured {
            distance: if outside { distance } else { -distance },
            unsigned: false,
        }
    }

    /// The normal at a nearest point shared by `ties`: a face's normal, the sum
    /// of two faces' at an edge, and angle-weighted at a corner. Its side is
    /// exact for a closed shell (Bærentzen and Aanæs, 2005).
    fn pseudo_normal(&self, ties: &[(usize, Vec3)]) -> Vec3 {
        ties.iter()
            .map(|&(index, nearest)| {
                let corners = self.triangles[index];
                let weight = (0..3)
                    .find(|&corner| corners[corner].distance(nearest) < TIE)
                    .map_or(1., |corner| {
                        let at = corners[corner];
                        (corners[(corner + 1) % 3] - at)
                            .angle_between(corners[(corner + 2) % 3] - at)
                    });
                self.normals[index] * weight
            })
            .sum()
    }

    /// How many times `shell` winds around `point`: ±1 inside, 0 outside
    /// (Jacobson, Kavan and Sorkine-Hornung, 2013).
    fn winding(&self, point: Vec3, shell: u32) -> f64 {
        let solid_angle: f64 = self
            .triangles
            .iter()
            .zip(&self.shell)
            .filter(|(_, owner)| **owner == shell)
            .map(|(corners, _)| {
                let [a, b, c] = corners.map(|corner| (corner - point).as_dvec3());
                let (la, lb, lc) = (a.length(), b.length(), c.length());
                let numerator = a.dot(b.cross(c));
                let denominator = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
                2. * numerator.atan2(denominator)
            })
            .sum();
        solid_angle / (4. * std::f64::consts::PI)
    }

    fn on_border(&self, index: usize, point: Vec3) -> bool {
        let [a, b, c] = self.triangles[index];
        [(a, b), (b, c), (c, a)]
            .into_iter()
            .zip(self.borders[index])
            .any(|((from, to), border)| {
                border && point.distance(closest_on_segment(point, from, to)) < TIE
            })
    }
}

/// An edge by its two end positions in tenths of a micrometre, lower first.
/// Edges are matched by position, because meshes split vertices at seams.
type Edge = (IVec3, IVec3);

/// The edge from `a` to `b`, and whether it runs from its lower end.
fn edge(a: Vec3, b: Vec3) -> (Edge, bool) {
    let key = |point: Vec3| (point * 100_000.).round().as_ivec3();
    let (a, b) = (key(a), key(b));
    if a.to_array() < b.to_array() {
        ((a, b), true)
    } else {
        ((b, a), false)
    }
}

/// Group triangles into shells joined by shared edges. A shell is closed when
/// every edge in it joins exactly two triangles that run it in opposite
/// directions, so their winding agrees. Returns each triangle's shell facing,
/// by the sign of the shell's volume, each triangle's shell and the shell counts.
fn shells(
    triangles: &[[Vec3; 3]],
    uses: &HashMap<Edge, Vec<(u32, bool)>>,
) -> (Vec<f32>, Vec<u32>, Shells) {
    let mut parent: Vec<usize> = (0..triangles.len()).collect();
    fn find(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    for sharing in uses.values() {
        for pair in sharing.windows(2) {
            let (a, b) = (
                find(&mut parent, pair[0].0 as usize),
                find(&mut parent, pair[1].0 as usize),
            );
            parent[a] = b;
        }
    }
    let mut watertight: HashMap<usize, bool> = HashMap::new();
    for sharing in uses.values() {
        let shell = find(&mut parent, sharing[0].0 as usize);
        let manifold = sharing.len() == 2 && sharing[0].1 != sharing[1].1;
        *watertight.entry(shell).or_insert(true) &= manifold;
    }
    // Six times each shell's signed volume, from the origin's tetrahedra.
    let mut volume: HashMap<usize, f64> = HashMap::new();
    for (index, [a, b, c]) in triangles.iter().enumerate() {
        let shell = find(&mut parent, index);
        *volume.entry(shell).or_default() += a.as_dvec3().dot(b.as_dvec3().cross(c.as_dvec3()));
    }
    let facing_of = |shell: usize| match watertight[&shell] {
        false => 0.,
        true if volume[&shell] < 0. => -1.,
        true => 1.,
    };
    let shell: Vec<u32> = (0..triangles.len())
        .map(|index| find(&mut parent, index) as u32)
        .collect();
    let facing = shell
        .iter()
        .map(|&owner| facing_of(owner as usize))
        .collect();
    let facings: Vec<f32> = watertight.keys().map(|&shell| facing_of(shell)).collect();
    let shells = Shells {
        closed: facings.iter().filter(|facing| **facing != 0.).count(),
        open: facings.iter().filter(|facing| **facing == 0.).count(),
        inside_out: facings.iter().filter(|facing| **facing < 0.).count(),
    };
    (facing, shell, shells)
}

fn closest_on_segment(point: Vec3, from: Vec3, to: Vec3) -> Vec3 {
    let along = to - from;
    let share = (point - from).dot(along) / along.length_squared().max(1e-12);
    from + along * share.clamp(0., 1.)
}

fn cell(point: Vec3) -> IVec3 {
    (point / CELL).floor().as_ivec3()
}

/// Which assets to measure against which, by their order in the request.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Pairs {
    /// Every asset against the first, such as each garment against the body.
    #[default]
    First,
    /// Every asset against every asset before it.
    All,
    /// `(outer, inner)` asset indices.
    List(Vec<(usize, usize)>),
}

impl Pairs {
    /// `(outer, inner)` index pairs among `count` assets.
    pub fn resolve(&self, count: usize) -> Vec<(usize, usize)> {
        match self {
            Self::First => (1..count).map(|outer| (outer, 0)).collect(),
            Self::All => (1..count)
                .flat_map(|outer| (0..outer).map(move |inner| (outer, inner)))
                .collect(),
            Self::List(pairs) => pairs.clone(),
        }
    }
}

/// One outer mesh measured against one inner mesh.
#[derive(Clone, Debug, Serialize)]
pub struct Clearance {
    pub vertices: usize,
    /// The smallest distance in metres; negative passes through. `None`
    /// when no vertex comes within 0.25 m.
    pub min_distance: Option<f64>,
    /// Where `min_distance` occurs.
    pub closest: Option<Spot>,
    /// Vertices inside or behind the inner surface.
    pub through: usize,
    /// Vertices outside it but nearer than the requested gap.
    pub within_gap: usize,
    /// The inner mesh has an open shell, which has no inside. Near it,
    /// within `sign_radius`, the nearest triangle's facing gives the side.
    pub inner_open: bool,
    pub inner_shells: Shells,
    /// Metres within which an open shell's facing signs a distance.
    pub sign_radius: f64,
    /// Vertices nearest an open shell but beyond the sign radius, measured unsigned.
    pub unsigned: usize,
    /// Joints with vertices through or within the gap, worst first.
    pub joints: Vec<JointClearance>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Spot {
    pub point: [f64; 3],
    pub joint: Option<String>,
    pub part: String,
    /// The distance here is unsigned: the nearest shell is open and far.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unsigned: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct JointClearance {
    pub joint: String,
    pub min_distance: f64,
    pub through: usize,
    pub within_gap: usize,
}

/// The sign radius for a gap: [`SIGN_RADIUS_GAPS`] gaps, at least [`MIN_SIGN_RADIUS`].
pub fn sign_radius(gap: f32) -> f32 {
    (gap * SIGN_RADIUS_GAPS).max(MIN_SIGN_RADIUS)
}

/// Measure every vertex of `outer` against `inner`, counting those closer than `gap` metres.
pub fn measure(outer: &[PosedPart], inner: &Surface, gap: f32) -> Clearance {
    let radius = sign_radius(gap);
    let shells = inner.shells();
    let mut report = Clearance {
        vertices: 0,
        min_distance: None,
        closest: None,
        through: 0,
        within_gap: 0,
        inner_open: shells.open > 0,
        inner_shells: shells,
        sign_radius: round_metres(f64::from(radius)),
        unsigned: 0,
        joints: Vec::new(),
    };
    let mut joints: BTreeMap<String, JointClearance> = BTreeMap::new();
    for part in outer {
        for (vertex, &point) in part.positions.iter().enumerate() {
            report.vertices += 1;
            let Some(measured) = inner.distance(point, radius) else {
                continue;
            };
            report.unsigned += usize::from(measured.unsigned);
            let distance = f64::from(measured.distance);
            let joint = part.joint(vertex).map(str::to_owned);
            if report.min_distance.is_none_or(|best| distance < best) {
                report.min_distance = Some(distance);
                report.closest = Some(Spot {
                    point: rounded(point),
                    joint: joint.clone(),
                    part: part.label.clone(),
                    unsigned: measured.unsigned,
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

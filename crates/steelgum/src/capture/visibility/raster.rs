//! Where an object's triangles fall on the frame: clipping in clip space and
//! counting covered pixel centres, without a GPU.
//!
//! The renderer's ID pass says which object won each pixel. This module
//! says which pixels each object would cover if nothing stood in front of
//! it, so the report can say how much of an object is hidden. Positions are
//! clip-space `[x, y, z, w]` as the renderer computes them, with reverse Z:
//! the near plane at `z = w` and depth falling to `z = 0` far away, which is
//! what Bevy's perspective and orthographic projections produce.

/// One triangle of a drawn mesh, in clip space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipTriangle {
    pub corners: [[f32; 4]; 3],
    /// Drawn from both sides. Otherwise only its front, counter-clockwise
    /// in normalised device coordinates, is drawn, as the renderer culls
    /// back faces.
    pub two_sided: bool,
}

/// Where an object's triangles lie relative to the camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Every corner is behind the camera's eye.
    BehindCamera,
    /// In front of the eye, covering this many pixel centres of the frame;
    /// zero when it lies outside the frame or nearer than the near plane.
    InFront,
}

/// Smallest `w` treated as in front of the eye, against division by zero.
const MIN_W: f32 = 1e-6;

/// Where `triangles` lie, from their corners alone.
pub fn placement(triangles: &[ClipTriangle]) -> Placement {
    let behind = triangles
        .iter()
        .flat_map(|triangle| triangle.corners)
        .all(|corner| corner[3] <= MIN_W);
    if behind && !triangles.is_empty() {
        Placement::BehindCamera
    } else {
        Placement::InFront
    }
}

/// Call `cover` once for each pixel centre of a `width` × `height` frame
/// that a front-facing part of `triangle` covers. Pixel `(0, 0)` is the
/// top-left. A pixel may be reported by several triangles of one mesh.
pub fn cover_triangle(
    triangle: &ClipTriangle,
    width: u32,
    height: u32,
    cover: &mut impl FnMut(u32, u32),
) {
    let polygon = clip(&triangle.corners);
    if polygon.len() < 3 {
        return;
    }
    let points: Vec<[f32; 2]> = polygon
        .iter()
        .map(|corner| to_pixels(corner, width, height))
        .collect();
    // Pixel space flips y, so a front face (counter-clockwise in device
    // coordinates) runs clockwise here, with a negative signed area.
    let area = signed_area(&points);
    if area == 0.0 || (area > 0.0 && !triangle.two_sided) {
        return;
    }
    for fan in 1..points.len() - 1 {
        let mut corners = [points[0], points[fan], points[fan + 1]];
        // Edge tests below expect a positive signed area.
        if area < 0.0 {
            corners.swap(1, 2);
        }
        cover_flat(corners, width, height, cover);
    }
}

/// Keep the part of a triangle between the near plane (`z <= w`) and the
/// far end of depth (`z >= 0`). Returns the clipped convex polygon.
fn clip(corners: &[[f32; 4]; 3]) -> Vec<[f32; 4]> {
    let near = |corner: &[f32; 4]| corner[3] - corner[2];
    let far = |corner: &[f32; 4]| corner[2];
    let polygon = clip_plane(corners.to_vec(), near);
    let polygon = clip_plane(polygon, far);
    polygon
        .into_iter()
        .filter(|corner| corner[3] > MIN_W)
        .collect()
}

/// One Sutherland–Hodgman pass: keep the side where `distance >= 0`.
fn clip_plane(polygon: Vec<[f32; 4]>, distance: impl Fn(&[f32; 4]) -> f32) -> Vec<[f32; 4]> {
    let mut kept = Vec::with_capacity(polygon.len() + 2);
    for (index, current) in polygon.iter().enumerate() {
        let next = &polygon[(index + 1) % polygon.len()];
        let (here, there) = (distance(current), distance(next));
        if here >= 0.0 {
            kept.push(*current);
        }
        if (here >= 0.0) != (there >= 0.0) {
            let share = here / (here - there);
            kept.push(std::array::from_fn(|axis| {
                current[axis] + (next[axis] - current[axis]) * share
            }));
        }
    }
    kept
}

/// A clip-space corner in pixels: x right and y down from the top-left.
fn to_pixels(corner: &[f32; 4], width: u32, height: u32) -> [f32; 2] {
    let (x, y) = (corner[0] / corner[3], corner[1] / corner[3]);
    [
        (x * 0.5 + 0.5) * width as f32,
        (0.5 - y * 0.5) * height as f32,
    ]
}

fn signed_area(points: &[[f32; 2]]) -> f32 {
    let mut twice = 0.0;
    for (index, point) in points.iter().enumerate() {
        let next = points[(index + 1) % points.len()];
        twice += point[0] * next[1] - next[0] * point[1];
    }
    twice * 0.5
}

/// Cover the pixel centres inside one screen-space triangle with a positive
/// signed area. A centre exactly on an edge belongs to the triangle only on
/// its top or left edges, the GPU's fill rule, so triangles that share an
/// edge, and boxes that end on a pixel centre, count each pixel once.
fn cover_flat(corners: [[f32; 2]; 3], width: u32, height: u32, cover: &mut impl FnMut(u32, u32)) {
    let low = |axis: usize| {
        corners
            .iter()
            .map(|c| c[axis])
            .fold(f32::INFINITY, f32::min)
    };
    let high = |axis: usize| {
        corners
            .iter()
            .map(|c| c[axis])
            .fold(f32::NEG_INFINITY, f32::max)
    };
    // Pixel centres sit at half steps: pixel `i` spans `i` to `i + 1`.
    let first = |value: f32| (value - 0.5).ceil().max(0.0);
    let last = |value: f32, size: u32| (value - 0.5).floor().min(size as f32 - 1.0);
    let (left, right) = (first(low(0)), last(high(0), width));
    let (top, bottom) = (first(low(1)), last(high(1), height));
    if left > right || top > bottom {
        return;
    }
    let edges = [(0, 1), (1, 2), (2, 0)].map(|(from, to)| Edge::new(corners[from], corners[to]));
    // The bounds are clamped to the frame, so they are whole, non-negative
    // and fit in u32.
    let (left, right, top, bottom) = (left as u32, right as u32, top as u32, bottom as u32);
    for y in top..=bottom {
        for x in left..=right {
            let point = [x as f32 + 0.5, y as f32 + 0.5];
            if edges.iter().all(|edge| edge.owns(point)) {
                cover(x, y);
            }
        }
    }
}

/// One edge of a triangle with a positive signed area in pixel space,
/// where the inside lies where [`Edge::value`] is positive.
struct Edge {
    from: [f32; 2],
    delta: [f32; 2],
    /// A top edge (flat, running right) or a left edge (running up).
    top_left: bool,
}

impl Edge {
    fn new(from: [f32; 2], to: [f32; 2]) -> Self {
        let delta = [to[0] - from[0], to[1] - from[1]];
        Self {
            from,
            delta,
            top_left: delta[1] < 0.0 || (delta[1] == 0.0 && delta[0] > 0.0),
        }
    }

    fn value(&self, point: [f32; 2]) -> f32 {
        self.delta[0] * (point[1] - self.from[1]) - self.delta[1] * (point[0] - self.from[0])
    }

    fn owns(&self, point: [f32; 2]) -> bool {
        let value = self.value(point);
        value > 0.0 || (value == 0.0 && self.top_left)
    }
}

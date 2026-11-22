//! Basic box projection used to exercise the viewport without a Bevy renderer.
use crate::{SceneObject, rendering::RenderEnvironment};

pub struct PreviewCamera {
    /// Row-major world-to-clip matrix. Z uses the 0–1 depth convention.
    pub clip_from_world: [[f32; 4]; 4],
    pub eye: [f32; 3],
}

pub struct Face {
    pub points: Vec<[f32; 2]>,
    pub color: [u8; 3],
    depth: f32,
}

const FACES: [[usize; 4]; 6] = [
    [0, 4, 6, 2],
    [1, 3, 7, 5],
    [0, 1, 5, 4],
    [2, 6, 7, 3],
    [0, 2, 3, 1],
    [4, 5, 7, 6],
];

pub fn boxes<'a>(
    camera: &PreviewCamera,
    objects: impl IntoIterator<Item = &'a SceneObject>,
    environment: RenderEnvironment,
    flat: bool,
) -> Vec<Face> {
    let sun_length = magnitude(environment.sun_from).sqrt();
    let mut faces = Vec::new();
    for object in objects {
        let corners = std::array::from_fn::<_, 8, _>(|index| {
            let point = std::array::from_fn::<_, 4, _>(|axis| {
                if axis == 3 {
                    1.
                } else {
                    let sign = if index & (1 << axis) != 0 { 0.5 } else { -0.5 };
                    object.center[axis] + object.size[axis] * sign
                }
            });
            camera
                .clip_from_world
                .map(|row| row.into_iter().zip(point).map(|(a, b)| a * b).sum())
        });
        for (index, face) in FACES.into_iter().enumerate() {
            let axis = index / 2;
            let sign = if index % 2 == 0 { -1. } else { 1. };
            let mut center = object.center;
            center[axis] += sign * object.size[axis] * 0.5;
            let delta = std::array::from_fn(|axis| center[axis] - camera.eye[axis]);
            let polygon = clip(face.map(|corner| corners[corner]));
            if polygon.len() < 3 || polygon.iter().any(|p| p[3] <= f32::EPSILON) {
                continue;
            }
            let diffuse =
                ((environment.sun_from[axis] * sign) / sun_length.max(f32::EPSILON)).max(0.);
            let color = if flat {
                object.color
            } else {
                std::array::from_fn(|channel| {
                    let ambient = environment.ambient_brightness / 650.;
                    let sun = environment.sun_illuminance / 9_000.
                        * diffuse
                        * f32::from(environment.sun_color[channel])
                        / 255.;
                    (f32::from(object.color[channel]) * (ambient + sun)).clamp(0., 255.) as u8
                })
            };
            faces.push(Face {
                points: polygon.iter().map(|p| [p[0] / p[3], p[1] / p[3]]).collect(),
                color,
                depth: magnitude(delta),
            });
        }
    }
    faces.sort_by(|left, right| right.depth.total_cmp(&left.depth));
    faces
}

fn magnitude(v: [f32; 3]) -> f32 {
    v.into_iter()
        .map(|coordinate| coordinate * coordinate)
        .sum()
}

fn clip(corners: [[f32; 4]; 4]) -> Vec<[f32; 4]> {
    let mut polygon = corners.to_vec();
    for (axis, sign, w) in [
        (0, 1., 1.),
        (0, -1., 1.),
        (1, 1., 1.),
        (1, -1., 1.),
        (2, 1., 0.),
        (2, -1., 1.),
    ] {
        let distance = |p: [f32; 4]| sign * p[axis] + w * p[3];
        let old = std::mem::take(&mut polygon);
        let Some(mut last) = old.last().copied() else {
            break;
        };
        for point in old {
            let (from, to) = (distance(last), distance(point));
            if (from < 0.) != (to < 0.) {
                let fraction = from / (from - to);
                polygon.push(std::array::from_fn(|axis| {
                    last[axis] + fraction * (point[axis] - last[axis])
                }));
            }
            if to >= 0. {
                polygon.push(point);
            }
            last = point;
        }
    }
    polygon
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_a_face_at_the_near_plane() {
        let points = clip([
            [-0.5, 0., 0.5, 1.],
            [0.5, 0., 0.5, 1.],
            [0.5, 0.5, 1.5, 1.],
            [-0.5, 0.5, 1.5, 1.],
        ]);
        assert_eq!(points.len(), 4);
        assert!(points.iter().all(|p| p[2] <= p[3]));
        assert_eq!(points.iter().filter(|p| p[2] == p[3]).count(), 2);
    }
}

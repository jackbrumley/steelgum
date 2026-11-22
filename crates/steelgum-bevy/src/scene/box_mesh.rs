//! Unit boxes with box-projected texture coordinates for one scene object.
//!
//! The mesh stays a unit cube, so the object's transform still scales it to
//! size, but each face's UVs come from the object's real dimensions. A
//! texture therefore keeps its size in metres on a box of any shape.

use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
};
use steelgum::materials::{UvMapping, UvProjection};

/// One face: its normal, and the world axes and signs that map to U and V.
///
/// U runs to the right and V down the image when looking at the face from
/// outside, with vertical faces upright. The tangent follows +U and the
/// bitangent (normal × tangent) points up the image, as OpenGL normal maps expect.
struct Face {
    normal: Vec3,
    u: (usize, f32),
    v: (usize, f32),
}

const FACES: [Face; 6] = [
    Face {
        normal: Vec3::X,
        u: (2, -1.),
        v: (1, -1.),
    },
    Face {
        normal: Vec3::NEG_X,
        u: (2, 1.),
        v: (1, -1.),
    },
    Face {
        normal: Vec3::Z,
        u: (0, 1.),
        v: (1, -1.),
    },
    Face {
        normal: Vec3::NEG_Z,
        u: (0, -1.),
        v: (1, -1.),
    },
    Face {
        normal: Vec3::Y,
        u: (0, 1.),
        v: (2, 1.),
    },
    Face {
        normal: Vec3::NEG_Y,
        u: (0, 1.),
        v: (2, -1.),
    },
];

/// A unit cube whose UVs tile `mapping.tile_size` metres per repeat on a box at `center` with `size`.
pub fn box_mesh(center: [f32; 3], size: [f32; 3], mapping: UvMapping) -> Mesh {
    let size = Vec3::from_array(size);
    // The point that UV (0, 0) is measured from.
    let origin = match mapping.projection {
        UvProjection::WorldBox => Vec3::ZERO,
        UvProjection::ObjectBox => Vec3::from_array(center) - size * 0.5,
    };
    let center = Vec3::from_array(center);
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut uvs = Vec::with_capacity(24);
    let mut tangents = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for face in &FACES {
        let (u_axis, u_sign) = face.u;
        let (v_axis, v_sign) = face.v;
        let mut u_dir = Vec3::ZERO;
        u_dir[u_axis] = u_sign;
        let mut v_dir = Vec3::ZERO;
        v_dir[v_axis] = v_sign;
        let first = positions.len() as u32;
        for (a, b) in [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)] {
            let local = face.normal * 0.5 + u_dir * (a * 0.5) + v_dir * (b * 0.5);
            let world = center + local * size - origin;
            positions.push(local.to_array());
            normals.push(face.normal.to_array());
            uvs.push([
                world[u_axis] * u_sign / mapping.tile_size,
                world[v_axis] * v_sign / mapping.tile_size,
            ]);
            tangents.push([u_dir.x, u_dir.y, u_dir.z, 1.]);
        }
        // Counter-clockwise seen from outside: U right, V down means (0,1,2) winds clockwise.
        indices.extend([first, first + 2, first + 1, first, first + 3, first + 2]);
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, tangents)
    .with_inserted_indices(Indices::U32(indices))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::mesh::VertexAttributeValues;

    fn uvs(mesh: &Mesh) -> Vec<[f32; 2]> {
        match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(VertexAttributeValues::Float32x2(uvs)) => uvs.clone(),
            _ => panic!("box meshes carry UVs"),
        }
    }

    fn positions(mesh: &Mesh) -> Vec<Vec3> {
        match mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(points)) => {
                points.iter().copied().map(Vec3::from_array).collect()
            }
            _ => panic!("box meshes carry positions"),
        }
    }

    #[test]
    fn faces_wind_outward_and_bitangents_point_up_the_image() {
        let mesh = box_mesh(
            [0.; 3],
            [1.; 3],
            UvMapping {
                projection: UvProjection::WorldBox,
                tile_size: 1.,
            },
        );
        let points = positions(&mesh);
        let uvs = uvs(&mesh);
        let Some(Indices::U32(indices)) = mesh.indices() else {
            panic!("box meshes are indexed");
        };
        for (number, face) in FACES.iter().enumerate() {
            let [a, b, c] = [0, 1, 2].map(|corner| points[indices[number * 6 + corner] as usize]);
            assert!(
                (b - a).cross(c - a).dot(face.normal) > 0.,
                "face {number} winds inward"
            );
            // V decreases toward the image top, which must be normal × tangent.
            let mut u_dir = Vec3::ZERO;
            u_dir[face.u.0] = face.u.1;
            let up = face.normal.cross(u_dir);
            let first = number * 4;
            let rise = points[first + 3] - points[first];
            let v_change = uvs[first + 3][1] - uvs[first][1];
            assert!(
                rise.dot(up) * v_change < 0.,
                "face {number} has V running up the image"
            );
        }
    }

    #[test]
    fn texture_repeats_follow_metres_on_any_box() {
        let mapping = UvMapping {
            projection: UvProjection::WorldBox,
            tile_size: 2.,
        };
        let mesh = box_mesh([10., 1., 0.], [8., 2., 0.2], mapping);
        let uvs = uvs(&mesh);
        // The +Z face spans 8 m across and 2 m up: four repeats by one.
        let face = &uvs[8..12];
        assert!((face[1][0] - face[0][0] - 4.).abs() < 1e-5);
        assert!((face[3][1] - face[0][1] - 1.).abs() < 1e-5);
        // World projection continues the pattern from the world origin: x from 6 to 14 m.
        assert!((face[0][0] - 3.).abs() < 1e-5);
        let object = box_mesh(
            [10., 1., 0.],
            [8., 2., 0.2],
            UvMapping {
                projection: UvProjection::ObjectBox,
                ..mapping
            },
        );
        assert!(uvs_of_face(&object, 2)[0][0].abs() < 1e-5);
    }

    fn uvs_of_face(mesh: &Mesh, face: usize) -> Vec<[f32; 2]> {
        uvs(mesh)[face * 4..face * 4 + 4].to_vec()
    }
}

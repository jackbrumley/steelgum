//! A small textured model for material tests and visual checks: a crate
//! and a cut-out sign, both skinned to one `root` joint.
//!
//! The crate is a 1 m cube standing on the origin. Its material has a
//! colour texture of four coloured quadrants under a checker, a ridged
//! normal map without tangents in the file, a metallic-roughness map
//! (left half smooth metal, right half rough paint) and an occlusion map
//! read through `TEXCOORD_1`. The sign is a double-sided 0.8 m square to
//! the crate's left seen from the front (−Z), with an alpha-masked disc
//! pattern, an emissive orange glow, a 2 × 2 texture transform and a
//! nearest, mirrored sampler.

use std::f32::consts::TAU;
use std::io::Cursor;
use std::path::Path;

use glam::Vec3;
use serde_json::{Value, json};

use crate::fixture::{Buffer, container};

/// The fixture as one GLB with embedded PNG images.
pub fn glb() -> Vec<u8> {
    let (mut document, mut buffer) = geometry();
    let images: Vec<Value> = images()
        .into_iter()
        .map(|(name, png)| {
            let view = buffer.blob(&png);
            json!({"name": name, "bufferView": view, "mimeType": "image/png"})
        })
        .collect();
    document["images"] = Value::Array(images);
    finish(&mut document, buffer.views, buffer.accessors);
    document["buffers"] = json!([{"byteLength": buffer.bytes.len()}]);
    container(&document, buffer.bytes)
}

/// The fixture as `textured.gltf` with `textured.bin` and one PNG file per
/// image in `folder`.
pub fn write_gltf(folder: &Path) -> std::io::Result<()> {
    let (mut document, buffer) = geometry();
    let mut images = Vec::new();
    for (name, png) in self::images() {
        let file = format!("{name}.png");
        std::fs::write(folder.join(&file), png)?;
        images.push(json!({"name": name, "uri": file}));
    }
    document["images"] = Value::Array(images);
    finish(&mut document, buffer.views, buffer.accessors);
    document["buffers"] = json!([{"byteLength": buffer.bytes.len(), "uri": "textured.bin"}]);
    std::fs::write(folder.join("textured.bin"), &buffer.bytes)?;
    std::fs::write(
        folder.join("textured.gltf"),
        serde_json::to_vec_pretty(&document)?,
    )
}

/// The image names, in the order the materials index them.
pub const IMAGES: [&str; 5] = ["paint", "ridges", "metal-rough", "occlusion", "sign"];

fn finish(document: &mut Value, views: Vec<Value>, accessors: Vec<Value>) {
    document["bufferViews"] = Value::Array(views);
    document["accessors"] = Value::Array(accessors);
}

/// One mesh's vertices, before they are written to the buffer.
#[derive(Default)]
struct Shape {
    positions: Vec<f32>,
    normals: Vec<f32>,
    uv0: Vec<f32>,
    uv1: Vec<f32>,
    indices: Vec<u16>,
}

impl Shape {
    /// A square face: `right` × `up` points along `normal`, so its
    /// corners run counter-clockwise seen from outside.
    fn face(&mut self, center: Vec3, normal: Vec3, right: Vec3, up: Vec3, half: f32) {
        let first = (self.positions.len() / 3) as u16;
        for [x, y] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            let corner = center + (right * x + up * y) * half;
            self.positions.extend(corner.to_array());
            self.normals.extend(normal.to_array());
            let (u, v) = ((x + 1.) * 0.5, 1. - (y + 1.) * 0.5);
            self.uv0.extend([u, v]);
            self.uv1.extend([1. - u, 1. - v]);
        }
        self.indices
            .extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
    }

    fn write(&self, buffer: &mut Buffer, second_uv: bool) -> Value {
        let count = self.positions.len() / 3;
        let mut attributes = json!({
            "POSITION": buffer.floats(&self.positions, "VEC3", count, true),
            "NORMAL": buffer.floats(&self.normals, "VEC3", count, false),
            "TEXCOORD_0": buffer.floats(&self.uv0, "VEC2", count, false),
            "JOINTS_0": buffer.integers(&vec![0; count * 4], "VEC4", count),
            "WEIGHTS_0": buffer.floats(
                &(0..count).flat_map(|_| [1., 0., 0., 0.]).collect::<Vec<_>>(),
                "VEC4",
                count,
                false,
            ),
        });
        if second_uv {
            attributes["TEXCOORD_1"] = json!(buffer.floats(&self.uv1, "VEC2", count, false));
        }
        json!({
            "attributes": attributes,
            "indices": buffer.integers(&self.indices, "SCALAR", self.indices.len()),
        })
    }
}

fn geometry() -> (Value, Buffer) {
    let mut crate_shape = Shape::default();
    let center = Vec3::new(0., 0.5, 0.);
    for (normal, right, up) in [
        (Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        (Vec3::X, Vec3::NEG_Z, Vec3::Y),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_Y, Vec3::X, Vec3::Z),
    ] {
        crate_shape.face(center + normal * 0.5, normal, right, up, 0.5);
    }
    let mut sign = Shape::default();
    // Facing the front camera, whose right is world −X.
    sign.face(
        Vec3::new(1.1, 0.6, -0.2),
        Vec3::NEG_Z,
        Vec3::NEG_X,
        Vec3::Y,
        0.4,
    );

    let mut buffer = Buffer::default();
    let mut crate_primitive = crate_shape.write(&mut buffer, true);
    crate_primitive["material"] = json!(0);
    let mut sign_primitive = sign.write(&mut buffer, false);
    sign_primitive["material"] = json!(1);
    let inverse = buffer.floats(&glam::Mat4::IDENTITY.to_cols_array(), "MAT4", 1, false);
    let twice = json!({"KHR_texture_transform": {"scale": [2, 2]}});
    let document = json!({
        "asset": {"version": "2.0"},
        "extensionsUsed": ["KHR_texture_transform"],
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "Armature", "children": [1, 2, 3]},
            {"name": "root"},
            {"name": "Crate", "mesh": 0, "skin": 0},
            {"name": "Sign", "mesh": 1, "skin": 0},
        ],
        "skins": [{"name": "Rig", "joints": [1], "inverseBindMatrices": inverse, "skeleton": 1}],
        "meshes": [
            {"name": "CrateMesh", "primitives": [crate_primitive]},
            {"name": "SignMesh", "primitives": [sign_primitive]},
        ],
        "materials": [
            {
                "name": "Painted",
                "pbrMetallicRoughness": {
                    "baseColorTexture": {"index": 0},
                    "metallicRoughnessTexture": {"index": 2},
                },
                "normalTexture": {"index": 1},
                "occlusionTexture": {"index": 3, "texCoord": 1},
            },
            {
                "name": "Sign",
                "pbrMetallicRoughness": {
                    "baseColorTexture": {"index": 4, "extensions": twice},
                    "metallicFactor": 0,
                    "roughnessFactor": 0.6,
                },
                "emissiveFactor": [0.9, 0.45, 0.1],
                "emissiveTexture": {"index": 4, "extensions": twice},
                "alphaMode": "MASK",
                "alphaCutoff": 0.4,
                "doubleSided": true,
            },
        ],
        "samplers": [{}, {"magFilter": 9728, "wrapS": 33648, "wrapT": 33071}],
        "textures": [
            {"source": 0, "sampler": 0},
            {"source": 1, "sampler": 0},
            {"source": 2, "sampler": 0},
            {"source": 3, "sampler": 0},
            {"source": 4, "sampler": 1},
        ],
    });
    (document, buffer)
}

/// Each image as a PNG file, in [`IMAGES`] order.
fn images() -> Vec<(&'static str, Vec<u8>)> {
    let paint = image::RgbaImage::from_fn(64, 64, |x, y| {
        let quadrant = [[200, 60, 50], [60, 170, 80], [50, 90, 200], [230, 200, 60]]
            [(y / 32 * 2 + x / 32) as usize];
        let shade = if (x / 8 + y / 8) % 2 == 0 { 1. } else { 0.75 };
        let [r, g, b] = quadrant.map(|channel: u8| (f32::from(channel) * shade) as u8);
        image::Rgba([r, g, b, 255])
    });
    let ridges = image::RgbaImage::from_fn(32, 32, |_, y| {
        let slope = (y as f32 / 8. * TAU).sin() * 0.6;
        let normal = Vec3::new(0., slope, 1.).normalize();
        let [r, g, b] = (normal * 0.5 + 0.5)
            .to_array()
            .map(|value| (value * 255.).round() as u8);
        image::Rgba([r, g, b, 255])
    });
    let metal_rough = image::RgbaImage::from_fn(16, 16, |x, _| {
        if x < 8 {
            image::Rgba([0, 50, 255, 255])
        } else {
            image::Rgba([0, 220, 0, 255])
        }
    });
    let occlusion = image::RgbaImage::from_fn(16, 16, |x, y| {
        let edge = [x, y, 15 - x, 15 - y].into_iter().min().unwrap_or(0);
        let value = 120 + (edge * 135 / 7).min(135) as u8;
        image::Rgba([value, value, value, 255])
    });
    let sign = image::RgbaImage::from_fn(32, 32, |x, y| {
        let (dx, dy) = (x as f32 - 15.5, y as f32 - 15.5);
        let inside = dx * dx + dy * dy <= 14. * 14.;
        let stripe = if x / 4 % 2 == 0 {
            [250, 150, 40]
        } else {
            [250, 240, 220]
        };
        image::Rgba([
            stripe[0],
            stripe[1],
            stripe[2],
            if inside { 255 } else { 0 },
        ])
    });
    [paint, ridges, metal_rough, occlusion, sign]
        .into_iter()
        .zip(IMAGES)
        .map(|(pixels, name)| {
            let mut png = Vec::new();
            pixels
                .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
                .expect("fixture PNG");
            (name, png)
        })
        .collect()
}

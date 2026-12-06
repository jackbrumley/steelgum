//! Tiny skinned GLB files generated for tests: a three-joint column and a
//! sleeve that shares its joint names.
//!
//! The column stands on the origin, 3 m tall and 0.2 m square. `hips` is at
//! y = 0, `spine` at y = 1 and `head` at y = 2, each weighted fully to the
//! skin from its height up to the next joint.

use glam::{Mat4, Vec3};
use serde_json::{Value, json};

pub const JOINTS: [&str; 3] = ["hips", "spine", "head"];
/// Vertex rings, from the floor up.
const LEVELS: [f32; 7] = [0., 0.5, 1., 1.5, 2., 2.5, 3.];

/// The column: 0.1 m half-width with one clip and one morph target.
pub fn column() -> Vec<u8> {
    let rings: Vec<(f32, usize)> = LEVELS
        .iter()
        .map(|&y| (y, (y.floor() as usize).min(2)))
        .collect();
    glb(&Spec {
        half_width: 0.1,
        rings: &rings,
        // JOINTS_0 indices refer to this order.
        joint_order: [0, 1, 2],
        material: ("Paint", [0.8, 0.6, 0.5, 1.]),
        clip: true,
        morph: true,
    })
}

/// A sleeve around the spine, 0.15 m half-width, whose skin lists the joints in reverse order.
pub fn sleeve() -> Vec<u8> {
    let rings = [(1., 1), (1.5, 1), (1.9, 1)];
    glb(&Spec {
        half_width: 0.15,
        rings: &rings,
        joint_order: [2, 1, 0],
        material: ("Cloth", [0.2, 0.4, 0.2, 1.]),
        clip: false,
        morph: false,
    })
}

/// A 1 × 1 RGBA PNG.
const PIXEL_PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

/// A 1 m square panel standing on the origin with one UV set and a base
/// colour texture embedded as a PNG, for asset import.
pub fn textured_panel() -> Vec<u8> {
    use base64::Engine as _;
    let png = base64::engine::general_purpose::STANDARD
        .decode(PIXEL_PNG)
        .expect("the fixture PNG is base64");
    let positions = [-0.5, 0., 0., 0.5, 0., 0., 0.5, 1., 0., -0.5, 1., 0.];
    let uvs = [0., 1., 1., 1., 1., 0., 0., 0.];
    let mut buffer = Buffer::default();
    let position = buffer.floats(&positions, "VEC3", 4, true);
    let uv = buffer.floats(&uvs, "VEC2", 4, false);
    let index = buffer.integers(&[0, 1, 2, 0, 2, 3], "SCALAR", 6);
    let image = buffer.blob(&png);
    let document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Panel", "mesh": 0}],
        "meshes": [{"name": "PanelMesh", "primitives": [{
            "attributes": {"POSITION": position, "TEXCOORD_0": uv},
            "indices": index, "material": 0,
        }]}],
        "materials": [{
            "name": "Painted",
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0},
        }],
        "textures": [{"source": 0}],
        "images": [{"name": "pixel", "bufferView": image, "mimeType": "image/png"}],
    });
    pack(document, buffer)
}

struct Spec<'a> {
    half_width: f32,
    /// Height and bone of each ring of four vertices.
    rings: &'a [(f32, usize)],
    /// Skin joint slot to bone: `joint_order[slot]` is an index into [`JOINTS`].
    joint_order: [usize; 3],
    material: (&'a str, [f32; 4]),
    clip: bool,
    morph: bool,
}

#[derive(Default)]
pub struct Buffer {
    pub bytes: Vec<u8>,
    pub views: Vec<Value>,
    pub accessors: Vec<Value>,
}

impl Buffer {
    pub fn floats(&mut self, values: &[f32], kind: &str, count: usize, bounds: bool) -> usize {
        let offset = self.bytes.len();
        for value in values {
            self.bytes.extend_from_slice(&value.to_le_bytes());
        }
        let mut accessor = json!({
            "bufferView": self.view(offset), "componentType": 5126, "count": count, "type": kind,
        });
        if bounds {
            let points: Vec<Vec3> = values
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&point| Vec3::from_array(point))
                .collect();
            let min = points.iter().copied().fold(Vec3::INFINITY, Vec3::min);
            let max = points.iter().copied().fold(Vec3::NEG_INFINITY, Vec3::max);
            accessor["min"] = json!(min.to_array());
            accessor["max"] = json!(max.to_array());
        }
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    pub fn integers(&mut self, values: &[u16], kind: &str, count: usize) -> usize {
        let offset = self.bytes.len();
        for value in values {
            self.bytes.extend_from_slice(&value.to_le_bytes());
        }
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let view = self.view(offset);
        self.accessors.push(json!({
            "bufferView": view, "componentType": 5123, "count": count, "type": kind,
        }));
        self.accessors.len() - 1
    }

    /// Raw bytes, such as an encoded image, in a view of their own.
    pub fn blob(&mut self, bytes: &[u8]) -> usize {
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        let view = self.view(offset);
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        view
    }

    fn view(&mut self, offset: usize) -> usize {
        self.views.push(json!({
            "buffer": 0, "byteOffset": offset, "byteLength": self.bytes.len() - offset,
        }));
        self.views.len() - 1
    }
}

fn glb(spec: &Spec) -> Vec<u8> {
    let corners = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
    let mut positions = Vec::new();
    let mut joints = Vec::new();
    let mut weights = Vec::new();
    for &(y, bone) in spec.rings {
        let slot = spec
            .joint_order
            .iter()
            .position(|&order| order == bone)
            .expect("every bone has a slot") as u16;
        for [x, z] in corners {
            positions.extend([x * spec.half_width, y, z * spec.half_width]);
            joints.extend([slot, 0, 0, 0]);
            weights.extend([1., 0., 0., 0.]);
        }
    }
    let mut indices = Vec::new();
    for ring in 0..spec.rings.len() as u16 - 1 {
        for side in 0..4 {
            let (a, b) = (ring * 4 + side, ring * 4 + (side + 1) % 4);
            let (c, d) = (a + 4, b + 4);
            // Counter-clockwise seen from outside.
            indices.extend([a, c, b, b, c, d]);
        }
    }
    let count = positions.len() / 3;
    let mut buffer = Buffer::default();
    let position = buffer.floats(&positions, "VEC3", count, true);
    let joint = buffer.integers(&joints, "VEC4", count);
    let weight = buffer.floats(&weights, "VEC4", count, false);
    let index = buffer.integers(&indices, "SCALAR", indices.len());
    let inverse: Vec<f32> = spec
        .joint_order
        .iter()
        .flat_map(|&bone| Mat4::from_translation(Vec3::new(0., -(bone as f32), 0.)).to_cols_array())
        .collect();
    let inverse = buffer.floats(&inverse, "MAT4", 3, false);

    let mut primitive = json!({
        "attributes": {"POSITION": position, "JOINTS_0": joint, "WEIGHTS_0": weight},
        "indices": index, "material": 0,
    });
    let mut mesh = json!({"name": format!("{}Mesh", spec.material.0)});
    if spec.morph {
        let deltas: Vec<f32> = (0..count).flat_map(|_| [0.05, 0., 0.]).collect();
        let target = buffer.floats(&deltas, "VEC3", count, true);
        primitive["targets"] = json!([{"POSITION": target}]);
        mesh["weights"] = json!([0.]);
        mesh["extras"] = json!({"targetNames": ["Bulge"]});
    }
    mesh["primitives"] = json!([primitive]);

    // Nodes: 0 Armature, 1 hips, 2 spine, 3 head, 4 the mesh.
    let mut document = json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [
            {"name": "Armature", "children": [1, 4]},
            {"name": "hips", "children": [2]},
            {"name": "spine", "translation": [0, 1, 0], "children": [3]},
            {"name": "head", "translation": [0, 1, 0]},
            {"name": spec.material.0, "mesh": 0, "skin": 0},
        ],
        "skins": [{
            "name": "Rig",
            "joints": spec.joint_order.map(|bone| bone + 1),
            "inverseBindMatrices": inverse,
            "skeleton": 1,
        }],
        "meshes": [mesh],
        "materials": [{
            "name": spec.material.0,
            "pbrMetallicRoughness": {
                "baseColorFactor": spec.material.1, "metallicFactor": 0, "roughnessFactor": 0.7,
            },
        }],
    });
    if spec.clip {
        // A quarter turn of the spine about Z over one second.
        let half = std::f32::consts::FRAC_PI_4;
        let times = buffer.floats(&[0., 1.], "SCALAR", 2, false);
        let turns = buffer.floats(
            &[0., 0., 0., 1., 0., 0., half.sin(), half.cos()],
            "VEC4",
            2,
            false,
        );
        document["animations"] = json!([{
            "name": "Bend",
            "samplers": [{"input": times, "output": turns, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": 2, "path": "rotation"}}],
        }]);
    }
    pack(document, buffer)
}

/// Write `document` and `buffer` as a GLB file.
fn pack(mut document: Value, buffer: Buffer) -> Vec<u8> {
    document["accessors"] = Value::Array(buffer.accessors);
    document["bufferViews"] = Value::Array(buffer.views);
    document["buffers"] = json!([{"byteLength": buffer.bytes.len()}]);
    container(&document, buffer.bytes)
}

/// A GLB file of a document and its binary chunk.
pub fn container(document: &Value, binary: Vec<u8>) -> Vec<u8> {
    let mut text = serde_json::to_vec(document).expect("fixture JSON");
    while !text.len().is_multiple_of(4) {
        text.push(b' ');
    }
    let mut binary = binary;
    while !binary.len().is_multiple_of(4) {
        binary.push(0);
    }
    let total = 12 + 8 + text.len() + 8 + binary.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(text.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&text);
    glb.extend_from_slice(&(binary.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&binary);
    glb
}

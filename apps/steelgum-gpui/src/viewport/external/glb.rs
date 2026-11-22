use anyhow::Result;
use serde_json::{Value, json};

use super::Snapshot;

const CORNERS: [[f32; 3]; 8] = [
    [-0.5, -0.5, -0.5],
    [0.5, -0.5, -0.5],
    [-0.5, 0.5, -0.5],
    [0.5, 0.5, -0.5],
    [-0.5, -0.5, 0.5],
    [0.5, -0.5, 0.5],
    [-0.5, 0.5, 0.5],
    [0.5, 0.5, 0.5],
];

const SIDES: [([usize; 4], [f32; 3]); 6] = [
    ([0, 4, 6, 2], [-1., 0., 0.]),
    ([1, 3, 7, 5], [1., 0., 0.]),
    ([0, 1, 5, 4], [0., -1., 0.]),
    ([2, 6, 7, 3], [0., 1., 0.]),
    ([0, 2, 3, 1], [0., 0., -1.]),
    ([4, 5, 7, 6], [0., 0., 1.]),
];

pub(super) fn encode(scene: &Snapshot) -> Result<Vec<u8>> {
    let binary = cube();
    let mut nodes = Vec::new();
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    for (index, object) in scene.objects.iter().enumerate() {
        nodes.push(json!({
            "name": object.name.as_deref().unwrap_or(&object.id), "mesh": index,
            "translation": object.center, "scale": object.size
        }));
        meshes.push(json!({"primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2, "material": index
        }]}));
        let color = object.color.map(linear);
        materials.push(json!({"pbrMetallicRoughness": {
            "baseColorFactor": [color[0], color[1], color[2], 1.],
            "metallicFactor": 0., "roughnessFactor": 1.
        }}));
    }
    nodes.push(json!({
        "name":"Steelgum Camera", "camera":0,
        "translation":scene.position,"rotation":scene.orientation
    }));
    let camera = match scene.orthographic_height {
        Some(height) => json!({"type":"orthographic","orthographic":{
            "xmag": height * 8. / 9., "ymag": height * 0.5, "znear":scene.near, "zfar":scene.far
        }}),
        None => json!({"type":"perspective","perspective":{
            "yfov":scene.vertical_fov, "znear":scene.near, "zfar":scene.far
        }}),
    };
    let document = json!({
        "asset":{"version":"2.0","generator":"Steelgum"},
        "scene":0,"scenes":[{"nodes":(0..nodes.len()).collect::<Vec<_>>() }],
        "nodes":nodes,"meshes":meshes,"materials":materials,"cameras":[camera],
        "extras":{"steelgumLighting":scene.lighting},
        "buffers":[{"byteLength":binary.len()}],
        "bufferViews":[
            {"buffer":0,"byteOffset":0,"byteLength":288,"target":34962},
            {"buffer":0,"byteOffset":288,"byteLength":288,"target":34962},
            {"buffer":0,"byteOffset":576,"byteLength":72,"target":34963}
        ],
        "accessors":[
            {"bufferView":0,"componentType":5126,"count":24,"type":"VEC3","min":[-0.5,-0.5,-0.5],"max":[0.5,0.5,0.5]},
            {"bufferView":1,"componentType":5126,"count":24,"type":"VEC3"},
            {"bufferView":2,"componentType":5123,"count":36,"type":"SCALAR"}
        ]
    });
    pack(&document, &binary)
}

fn linear(channel: u8) -> f32 {
    let value = f32::from(channel) / 255.;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn cube() -> Vec<u8> {
    let mut binary = Vec::with_capacity(648);
    for (indices, _) in SIDES {
        binary.extend(
            indices
                .into_iter()
                .flat_map(|i| CORNERS[i].into_iter().flat_map(f32::to_le_bytes)),
        );
    }
    for (_, normal) in SIDES {
        binary.extend((0..4).flat_map(|_| normal.into_iter().flat_map(f32::to_le_bytes)));
    }
    for index in 0_u16..6 {
        binary.extend(
            [0, 1, 2, 0, 2, 3]
                .into_iter()
                .flat_map(|v| (index * 4 + v).to_le_bytes()),
        );
    }
    binary
}

fn pack(document: &Value, binary: &[u8]) -> Result<Vec<u8>> {
    let mut json = serde_json::to_vec(document)?;
    json.resize(json.len().next_multiple_of(4), b' ');
    let total = u32::try_from(28 + json.len() + binary.len())?;
    let mut encoded = Vec::with_capacity(total as usize);
    encoded.extend(b"glTF");
    encoded.extend(2_u32.to_le_bytes());
    encoded.extend(total.to_le_bytes());
    encoded.extend(u32::try_from(json.len())?.to_le_bytes());
    encoded.extend(b"JSON");
    encoded.extend(json);
    encoded.extend(u32::try_from(binary.len())?.to_le_bytes());
    encoded.extend(b"BIN\0");
    encoded.extend(binary);
    Ok(encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_chunks_match_gltf_header_and_alignment() -> Result<()> {
        let binary = cube();
        assert_eq!(binary.len(), 648);
        let glb = pack(&json!({"test":1}), &binary)?;
        let size = |index| u32::from_le_bytes(glb[index..index + 4].try_into().unwrap()) as usize;
        assert_eq!(&glb[..4], b"glTF");
        assert_eq!(size(8), glb.len());
        let bin = 20 + size(12);
        assert_eq!(bin % 4, 0);
        assert_eq!(&glb[bin + 4..bin + 8], b"BIN\0");
        assert_eq!(&glb[bin + 8..], binary);
        Ok(())
    }
}

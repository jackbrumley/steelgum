//! What an asset import reports about a model: that it loads, its bounds,
//! joints, materials with their texture maps, UV sets and the size of each
//! texture image, and the files it names beside itself.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use serde::Serialize;

use crate::inspect::{InspectOptions, inspect};
use crate::load::{Model, buffers};
use crate::math::Aabb;
use crate::{ModelError, Result};
use steelgum_platform::error_chain::ErrorChain;

/// The summary `steelgum_import_asset` gives of a model it copied.
#[derive(Debug, Serialize)]
pub struct ModelImport {
    /// Model-space bounds in the rest pose, in metres.
    pub bounds: Aabb,
    pub meshes: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub joint_count: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<String>,
    pub materials: Vec<MaterialMaps>,
    /// The texture coordinate sets the meshes carry, such as `TEXCOORD_0`.
    pub uv_sets: Vec<String>,
    pub textures: Vec<TextureImage>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct MaterialMaps {
    pub name: String,
    /// The filled texture slots, such as `base_color` or `normal`.
    pub texture_maps: Vec<&'static str>,
}

/// One image the model's textures sample.
#[derive(Debug, Serialize)]
pub struct TextureImage {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    /// `embedded`, or the file beside the model.
    pub source: String,
    /// Width and height in pixels.
    pub size: [u32; 2],
}

/// Load the model at `path` and summarise it. Also returns the files the
/// model names beside itself, relative to its folder and decoded from
/// their URIs, for copying with it.
pub fn check(path: &Path) -> Result<(ModelImport, Vec<PathBuf>)> {
    let model = Model::load(path)?;
    let inspection = inspect(&model, &InspectOptions::default())?;
    let bytes = std::fs::read(path).map_err(|source| ModelError::Io {
        path: path.display().to_string(),
        source,
    })?;
    let gltf = gltf::Gltf::from_slice(&bytes).map_err(|source| ModelError::Gltf {
        path: path.display().to_string(),
        source,
    })?;
    let folder = path.parent().unwrap_or(Path::new("."));
    let files = external_files(&gltf)?;
    let textures = images(&gltf, folder)?;
    // A full inspection always reports meshes and bounds; only a joint
    // filter leaves them out.
    let meshes = inspection
        .meshes
        .ok_or_else(|| ModelError::invalid("the inspection left out the meshes"))?;
    let bounds = inspection
        .bounds
        .ok_or_else(|| ModelError::invalid("the inspection left out the bounds"))?;
    let uv_sets: BTreeSet<String> = meshes
        .iter()
        .flat_map(|mesh| &mesh.primitives)
        .flat_map(|primitive| &primitive.attributes)
        .filter(|attribute| attribute.starts_with("TEXCOORD_"))
        .cloned()
        .collect();
    let summary = ModelImport {
        bounds,
        vertices: meshes.iter().map(|mesh| mesh.vertices).sum(),
        triangles: meshes.iter().map(|mesh| mesh.triangles).sum(),
        meshes: meshes.len(),
        joint_count: inspection.skeleton.joint_count,
        joints: inspection
            .skeleton
            .joints
            .into_iter()
            .map(|joint| joint.name)
            .collect(),
        materials: model
            .materials
            .iter()
            .map(|material| MaterialMaps {
                name: material.name.clone(),
                texture_maps: material.textures().map(|(role, _)| role).collect(),
            })
            .collect(),
        uv_sets: uv_sets.into_iter().collect(),
        textures,
        animations: model
            .animations
            .iter()
            .map(|animation| animation.name.clone())
            .collect(),
    };
    Ok((summary, files))
}

/// The relative files a glTF document's buffers and images name.
fn external_files(gltf: &gltf::Gltf) -> Result<Vec<PathBuf>> {
    let buffers = gltf
        .document
        .buffers()
        .filter_map(|buffer| match buffer.source() {
            gltf::buffer::Source::Uri(uri) => Some(uri),
            gltf::buffer::Source::Bin => None,
        });
    let images = gltf
        .document
        .images()
        .filter_map(|image| match image.source() {
            gltf::image::Source::Uri { uri, .. } => Some(uri),
            gltf::image::Source::View { .. } => None,
        });
    let mut files = Vec::new();
    for uri in buffers.chain(images) {
        if uri.starts_with("data:") {
            continue;
        }
        let file = uri_path(uri)?;
        if !files.contains(&file) {
            files.push(file);
        }
    }
    Ok(files)
}

/// The path a relative URI reference names, percent-decoded. A URI with a
/// scheme, such as `https:`, names no file beside the model.
fn uri_path(uri: &str) -> Result<PathBuf> {
    let bytes = uri.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let byte = bytes
                .get(index + 1..index + 3)
                .and_then(|hex| std::str::from_utf8(hex).ok())
                .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                .ok_or_else(|| ModelError::invalid(format!("{uri:?} has a broken % escape")))?;
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    let text = String::from_utf8(decoded)
        .map_err(|_| ModelError::invalid(format!("{uri:?} does not decode to UTF-8")))?;
    if text
        .split_once(':')
        .is_some_and(|(scheme, _)| !scheme.contains('/'))
    {
        return Err(ModelError::invalid(format!(
            "it names {uri:?}, which is not a file beside the model; download it and place it beside the model"
        )));
    }
    let path = PathBuf::from(text);
    if path
        .components()
        .any(|component| !matches!(component, Component::Normal(_) | Component::CurDir))
    {
        // The importer refuses these; keep the path as written so its
        // error names it.
        return Ok(path);
    }
    Ok(path
        .components()
        .filter(|component| !matches!(component, Component::CurDir))
        .collect())
}

/// Every image with its size, read from its PNG or JPEG header.
fn images(gltf: &gltf::Gltf, folder: &Path) -> Result<Vec<TextureImage>> {
    let data = buffers(gltf, folder)?;
    let mut images = Vec::new();
    for image in gltf.document.images() {
        let name = image
            .name()
            .map_or_else(|| format!("image{}", image.index()), str::to_owned);
        let (bytes, mime_type, source) = match image.source() {
            gltf::image::Source::View { view, mime_type } => {
                let buffer = data.get(view.buffer().index()).ok_or_else(|| {
                    ModelError::invalid(format!("image {name} names a missing buffer"))
                })?;
                let bytes = buffer
                    .get(view.offset()..view.offset() + view.length())
                    .ok_or_else(|| {
                        ModelError::invalid(format!("image {name} runs past its buffer"))
                    })?
                    .to_vec();
                (bytes, Some(mime_type.to_owned()), "embedded".to_owned())
            }
            gltf::image::Source::Uri { uri, mime_type } => {
                let (bytes, source) = match uri.strip_prefix("data:") {
                    Some(data) => {
                        let (_, encoded) = data.split_once(";base64,").ok_or_else(|| {
                            ModelError::invalid(format!(
                                "image {name} is a data URI without base64"
                            ))
                        })?;
                        let bytes = base64::engine::general_purpose::STANDARD
                            .decode(encoded)
                            .map_err(|error| {
                                ModelError::invalid(format!(
                                    "image {name} is invalid base64: {}",
                                    ErrorChain(&error)
                                ))
                            })?;
                        (bytes, "embedded".to_owned())
                    }
                    None => {
                        let file = uri_path(uri)?;
                        let path = folder.join(&file);
                        let bytes = std::fs::read(&path).map_err(|source| ModelError::Io {
                            path: path.display().to_string(),
                            source,
                        })?;
                        (bytes, file.display().to_string())
                    }
                };
                (bytes, mime_type.map(str::to_owned), source)
            }
        };
        let size = image_size(&bytes).ok_or_else(|| {
            ModelError::invalid(format!("image {name} is not a PNG or JPEG image"))
        })?;
        images.push(TextureImage {
            name,
            mime_type,
            source,
            size,
        });
    }
    Ok(images)
}

/// The width and height of a PNG or JPEG image from its header.
fn image_size(bytes: &[u8]) -> Option<[u32; 2]> {
    steelgum::materials::png_dimensions(bytes).or_else(|| jpeg_size(bytes))
}

/// A JPEG's size from its first start-of-frame marker.
fn jpeg_size(bytes: &[u8]) -> Option<[u32; 2]> {
    if bytes.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        let marker = *bytes.get(at + 1)?;
        if *bytes.get(at)? != 0xFF {
            return None;
        }
        let length = usize::from(u16::from_be_bytes([
            *bytes.get(at + 2)?,
            *bytes.get(at + 3)?,
        ]));
        // SOF0 to SOF15, except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let height = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
            let width = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
            return Some([u32::from(width), u32::from(height)]);
        }
        at += 2 + length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    #[test]
    fn summarises_a_textured_model() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("panel.glb");
        std::fs::write(&path, fixture::textured_panel()).unwrap();
        let (summary, files) = check(&path).unwrap();
        assert!(files.is_empty());
        assert_eq!(summary.uv_sets, ["TEXCOORD_0"]);
        assert_eq!(summary.materials[0].texture_maps, ["base_color"]);
        assert_eq!(summary.textures[0].size, [1, 1]);
        assert_eq!(summary.textures[0].source, "embedded");
        assert_eq!(
            (summary.meshes, summary.vertices, summary.triangles),
            (1, 4, 2)
        );
        assert_eq!(summary.joint_count, 0);
        let column = folder.path().join("column.glb");
        std::fs::write(&column, fixture::column()).unwrap();
        let (column, _) = check(&column).unwrap();
        assert_eq!(column.joints, fixture::JOINTS);
        assert_eq!(column.animations, ["Bend"]);
    }

    #[test]
    fn decodes_the_files_a_model_names() {
        assert_eq!(
            uri_path("textures/wood%20color.png").unwrap(),
            PathBuf::from("textures/wood color.png")
        );
        assert_eq!(uri_path("./mesh.bin").unwrap(), PathBuf::from("mesh.bin"));
        assert_eq!(
            uri_path("../shared.png").unwrap(),
            PathBuf::from("../shared.png")
        );
        assert!(uri_path("https://example.com/a.png").is_err());
        assert!(uri_path("%zz").is_err());
    }

    #[test]
    fn reads_jpeg_sizes() {
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00,
            0x20, 0x00, 0x40,
        ];
        assert_eq!(image_size(&jpeg), Some([64, 32]));
        assert_eq!(image_size(b"GIF89a"), None);
    }
}

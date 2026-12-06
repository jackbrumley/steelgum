//! A glTF file's images: read with the model, decoded when a renderer asks.
//!
//! Reading keeps each image's encoded bytes, so a missing external file is
//! reported when the model loads, while inspecting or posing a model never
//! pays for decoding. [`ImageReader`] is the one decoder every preview uses.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use steelgum::identity::project_files::ProjectFiles;
use steelgum::rendering::material::{ImageRef, Pixels};
use steelgum_platform::error_chain::ErrorChain;

use crate::{Model, ModelError, Result};

/// One image of a glTF file, still encoded.
#[derive(Clone, Debug)]
pub struct Image {
    /// The glTF name, or `image{index}` when it has none.
    pub name: String,
    /// Where the bytes came from, for errors: the GLB, a data URI or a file.
    pub origin: String,
    bytes: Arc<[u8]>,
}

impl Image {
    /// Decode the PNG or JPEG into 8-bit RGBA.
    pub fn decode(&self) -> Result<Pixels> {
        decode(&self.bytes).map_err(|reason| {
            ModelError::invalid(format!("image {} ({}): {reason}", self.name, self.origin))
        })
    }
}

/// Reads the pixels image references name, keeping the last glTF file's
/// images so a model's textures are read from disk once.
pub struct ImageReader {
    root: PathBuf,
    files: ProjectFiles,
    last: Option<(PathBuf, Vec<Image>)>,
}

impl ImageReader {
    /// Relative paths resolve against `root`, the project folder, and file
    /// UUIDs through `files`, the project's identified files.
    pub fn new(root: &Path, files: ProjectFiles) -> Self {
        Self {
            root: root.to_owned(),
            files,
            last: None,
        }
    }

    pub fn pixels(&mut self, image: &ImageRef) -> Result<Pixels> {
        match image {
            ImageRef::Asset { file } => {
                let path = self
                    .files
                    .path(*file)
                    .map_err(|error| ModelError::invalid(ErrorChain(&error).to_string()))?;
                read_image_file(&self.root.join(path))
            }
            ImageRef::File { path } => read_image_file(&self.root.join(path)),
            ImageRef::Gltf { model, image } => {
                let path = self.root.join(model);
                let images = match self.last.take() {
                    Some((last, images)) if last == path => images,
                    _ => Model::read_images(&path)?,
                };
                let found = images.get(*image).ok_or_else(|| {
                    ModelError::invalid(format!(
                        "{} has {} images, so it has no image {image}",
                        path.display(),
                        images.len()
                    ))
                });
                let decoded = found.and_then(|found| {
                    found.decode().map_err(|error| {
                        ModelError::invalid(format!("{}: {}", path.display(), ErrorChain(&error)))
                    })
                });
                self.last = Some((path, images));
                decoded
            }
        }
    }
}

/// Read and decode a PNG or JPEG file.
fn read_image_file(path: &Path) -> Result<Pixels> {
    let bytes = std::fs::read(path).map_err(|source| ModelError::Io {
        path: path.display().to_string(),
        source,
    })?;
    decode(&bytes)
        .map_err(|reason| ModelError::invalid(format!("image {}: {reason}", path.display())))
}

fn decode(bytes: &[u8]) -> std::result::Result<Pixels, String> {
    let format = match bytes {
        [0x89, b'P', b'N', b'G', ..] => image::ImageFormat::Png,
        [0xFF, 0xD8, 0xFF, ..] => image::ImageFormat::Jpeg,
        _ => return Err("is neither PNG nor JPEG, the formats previews decode".into()),
    };
    let decoded = image::load_from_memory_with_format(bytes, format)
        .map_err(|error| format!("could not be decoded: {}", ErrorChain(&error)))?
        .to_rgba8();
    Ok(Pixels {
        width: decoded.width(),
        height: decoded.height(),
        rgba: decoded.into_raw(),
    })
}

/// Every image of a parsed glTF file. `buffers` are the file's loaded
/// buffers and `folder` resolves external image files.
pub(crate) fn read_images(
    document: &gltf::Document,
    buffers: &[Vec<u8>],
    folder: &Path,
) -> Result<Vec<Image>> {
    document
        .images()
        .map(|image| {
            let name = image
                .name()
                .map_or_else(|| format!("image{}", image.index()), str::to_owned);
            let (bytes, origin) = match image.source() {
                gltf::image::Source::View { view, .. } => {
                    let buffer = &buffers[view.buffer().index()];
                    let range = view.offset()..view.offset() + view.length();
                    let bytes = buffer.get(range).ok_or_else(|| {
                        ModelError::invalid(format!(
                            "image {name} runs past the end of buffer {}",
                            view.buffer().index()
                        ))
                    })?;
                    (bytes.to_vec(), "embedded".to_owned())
                }
                gltf::image::Source::Uri { uri, .. } => match uri.strip_prefix("data:") {
                    Some(data) => (data_uri(data, &name)?, "data URI".to_owned()),
                    None => {
                        let path: PathBuf = folder.join(uri);
                        let bytes = std::fs::read(&path).map_err(|source| ModelError::Io {
                            path: format!("{} (image {name})", path.display()),
                            source,
                        })?;
                        (bytes, path.display().to_string())
                    }
                },
            };
            Ok(Image {
                name,
                origin,
                bytes: bytes.into(),
            })
        })
        .collect()
}

fn data_uri(data: &str, name: &str) -> Result<Vec<u8>> {
    let (_, encoded) = data.split_once(";base64,").ok_or_else(|| {
        ModelError::invalid(format!("image {name} has a data URI that is not base64"))
    })?;
    base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| {
            ModelError::invalid(format!(
                "image {name} has an invalid data URI: {}",
                ErrorChain(&error)
            ))
        })
}

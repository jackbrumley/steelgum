//! Texture pixels for preview parts, read through `steelgum-model`.
//!
//! Every Bevy world that draws preview parts (isolated renders, strips,
//! the Asset Studio's live view and the scene viewport's preview models)
//! holds the [`PreviewMaterials`] made here, so glTF images and image files
//! are decoded by one reader.

use std::path::Path;

use steelgum::rendering::material::{ImageRef, Pixels};
use steelgum_bevy::scene::{ImageSource, PreviewMaterials};
use steelgum_model::images::ImageReader;
use steelgum_platform::error_chain::ErrorChain;

/// Preview materials whose relative image paths resolve against `root`.
pub(crate) fn preview_materials(root: &Path) -> PreviewMaterials {
    PreviewMaterials::new(ProjectImages(ImageReader::new(root)))
}

struct ProjectImages(ImageReader);

impl ImageSource for ProjectImages {
    fn pixels(&mut self, image: &ImageRef) -> Result<Pixels, String> {
        self.0
            .pixels(image)
            .map_err(|error| ErrorChain(&error).to_string())
    }
}

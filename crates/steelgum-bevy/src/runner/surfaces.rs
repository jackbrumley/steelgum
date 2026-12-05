//! The project's surface materials, checked against every scene the start
//! scene links to, then decoded once for the renderer before the game's
//! plugin builds, so its startup systems can draw with them. A run that
//! loads no assets checks the references but decodes nothing.

use std::path::Path;
use std::sync::Arc;

use bevy::prelude::*;
use steelgum::materials::{MaterialLibrary, check_references};
use steelgum::scene_links::LinkedScenes;

use crate::scene::SurfaceMaterials;
use steelgum_platform::error_chain::ErrorChain;

/// Load `materials.json`, reject any scene linked from `start` that names a
/// material it lacks, and, when `decode` is set, decode the textures into
/// the app's images. Needs the asset plugins. Without a project, or
/// without decoding, scenes draw in flat colours.
pub(crate) fn plugin(
    app: &mut App,
    root: Option<&Path>,
    start: Option<&Path>,
    decode: bool,
) -> Result<(), String> {
    let Some(root) = root else {
        app.init_resource::<SurfaceMaterials>();
        return Ok(());
    };
    let library = if decode {
        MaterialLibrary::load(root)
    } else {
        MaterialLibrary::load_definitions(root)
    }
    .map_err(|error| ErrorChain(&error).to_string())?;
    if let Some(start) = start {
        let linked =
            LinkedScenes::load(root, start).map_err(|error| ErrorChain(&error).to_string())?;
        for (path, file) in linked.iter() {
            check_references(library.as_ref(), &file.scene)
                .map_err(|error| format!("{}: {}", path.display(), ErrorChain(&error)))?;
        }
    }
    let surfaces = match library {
        // A rules-only playtest draws nothing, so it decodes no texture.
        Some(_) if !decode => SurfaceMaterials::default(),
        None => SurfaceMaterials::default(),
        Some(library) => {
            let mut images = app
                .world_mut()
                .get_resource_mut::<Assets<Image>>()
                .ok_or("The runner adds surface materials after the asset plugins")?;
            SurfaceMaterials::load(root, Arc::new(library), &mut images).map_err(|error| {
                format!("Could not load surface materials: {}", ErrorChain(&error))
            })?
        }
    };
    app.insert_resource(surfaces);
    Ok(())
}

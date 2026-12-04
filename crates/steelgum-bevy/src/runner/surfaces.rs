//! The project's surface materials, checked against every scene the start
//! scene links to, then decoded once for the renderer before the game's
//! plugin builds, so its startup systems can draw with them.

use std::path::Path;
use std::sync::Arc;

use bevy::prelude::*;
use steelgum::materials::{MaterialLibrary, check_references};
use steelgum::scene_links::LinkedScenes;

use crate::scene::SurfaceMaterials;
use steelgum::error_chain::ErrorChain;

/// Load `materials.json`, reject any scene linked from `start` that names a
/// material it lacks, and decode the textures into the app's images. Needs
/// the asset plugins. Without a project, scenes draw in flat colours.
pub(crate) fn plugin(
    app: &mut App,
    root: Option<&Path>,
    start: Option<&Path>,
) -> Result<(), String> {
    let Some(root) = root else {
        app.init_resource::<SurfaceMaterials>();
        return Ok(());
    };
    let library = MaterialLibrary::load(root).map_err(|error| ErrorChain(&error).to_string())?;
    if let Some(start) = start {
        let linked =
            LinkedScenes::load(root, start).map_err(|error| ErrorChain(&error).to_string())?;
        for (path, file) in linked.iter() {
            check_references(library.as_ref(), &file.scene)
                .map_err(|error| format!("{}: {}", path.display(), ErrorChain(&error)))?;
        }
    }
    let surfaces = match library {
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

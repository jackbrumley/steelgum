//! The step scripts, built into Steelgum so a recipe always runs the
//! script written for its format version, and written out for each run.

use std::io;
use std::path::{Path, PathBuf};

/// The script Blender starts; it imports the others from its folder.
const ENTRY: &str = "steelgum_recipe.py";

/// Every script, by file name.
const SCRIPTS: &[(&str, &str)] = &[
    (ENTRY, include_str!("../scripts/steelgum_recipe.py")),
    (
        "recipe_common.py",
        include_str!("../scripts/recipe_common.py"),
    ),
    (
        "recipe_render.py",
        include_str!("../scripts/recipe_render.py"),
    ),
    ("recipe_bake.py", include_str!("../scripts/recipe_bake.py")),
    (
        "procedural_nodes.py",
        include_str!("../scripts/procedural_nodes.py"),
    ),
    (
        "step_blockout.py",
        include_str!("../scripts/step_blockout.py"),
    ),
    ("step_mesh.py", include_str!("../scripts/step_mesh.py")),
    (
        "step_texture.py",
        include_str!("../scripts/step_texture.py"),
    ),
    ("step_bake.py", include_str!("../scripts/step_bake.py")),
    ("step_decal.py", include_str!("../scripts/step_decal.py")),
];

/// Write the scripts into a run's work folder and return the entry script.
pub(crate) fn write(folder: &Path) -> io::Result<PathBuf> {
    let scripts = folder.join("scripts");
    std::fs::create_dir(&scripts)?;
    for (name, text) in SCRIPTS {
        std::fs::write(scripts.join(name), text)?;
    }
    Ok(scripts.join(ENTRY))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_script_in_the_folder_is_built_in() -> io::Result<()> {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts");
        let mut on_disk: Vec<String> = std::fs::read_dir(folder)?
            .map(|entry| entry.map(|entry| entry.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<_>>()?;
        on_disk.retain(|name| name.ends_with(".py"));
        on_disk.sort();
        let mut built: Vec<String> = SCRIPTS.iter().map(|(name, _)| (*name).to_owned()).collect();
        built.sort();
        assert_eq!(on_disk, built);
        Ok(())
    }
}

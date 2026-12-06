//! The material library as a registered document kind.

use crate::kinds::{
    EngineKind, FileBase, KindContext, Location, NamedFile, Problem, Scope, Unheaded,
};

use super::{LIBRARY_VERSION, MATERIALS_FILE, MaterialError, MaterialLibrary};
use steelgum_platform::error_chain::ErrorChain;

impl EngineKind for MaterialLibrary {
    const ID: &'static str = "steelgum.surface-materials";
    const VERSION: u32 = LIBRARY_VERSION;
    const LABEL: &'static str = "Surface materials";
    const DESCRIPTION: &'static str = "The project's PBR surface materials: factors, optional 8-bit PNG texture maps and box-projected UVs. Scene objects name one with `material`.";
    const LOCATION: Location = Location::Fixed(MATERIALS_FILE);
    const SCOPE: Scope = Scope::Authored;
    // Version 1 predates the file header. Version 2 adds `kind` (step F3).
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        match self.validate().and_then(|()| match context.named_files {
            crate::kinds::NamedFiles::Check => self.check_files(context.root),
            crate::kinds::NamedFiles::Skip => Ok(()),
        }) {
            Ok(()) => Vec::new(),
            Err(error) => vec![Problem {
                pointer: self.pointer_to(&error),
                message: ErrorChain(&error).to_string(),
            }],
        }
    }

    fn named_files(&self) -> Vec<NamedFile> {
        let mut files = Vec::new();
        for (index, material) in self.materials.iter().enumerate() {
            for (role, path) in material.textures.paths() {
                files.push(NamedFile {
                    pointer: format!("/materials/{index}/textures/{role}"),
                    path: path.to_owned(),
                    base: FileBase::Project,
                });
            }
        }
        files
    }
}

impl MaterialLibrary {
    /// The JSON Pointer of the value a library error is about.
    fn pointer_to(&self, error: &MaterialError) -> String {
        // A repeated ID is reported at its last use, the one that repeats.
        let material = |id: &str, field: &str| match self
            .materials
            .iter()
            .rposition(|material| material.id == id)
        {
            Some(index) => format!("/materials/{index}{field}"),
            None => "/materials".to_owned(),
        };
        match error {
            MaterialError::InvalidId(id) => material(id, "/id"),
            MaterialError::InvalidName(id) => material(id, "/name"),
            MaterialError::InvalidFactors(id) => material(id, ""),
            MaterialError::InvalidTile(id) => material(id, "/uv/tile_size"),
            MaterialError::Texture {
                material: id, path, ..
            } => {
                let role = self
                    .material(id)
                    .and_then(|found| found.textures.paths().find(|(_, used)| used == path))
                    .map_or(String::new(), |(role, _)| format!("/{role}"));
                material(id, &format!("/textures{role}"))
            }
            MaterialError::UnsupportedVersion(_) => "/version".to_owned(),
            _ => "/materials".to_owned(),
        }
    }
}

//! Scene files as the registered document kind `steelgum.scene`: their
//! rules and the migration steps from older versions.
//!
//! Versions 1 to 6 stored `version` but no `kind`. Versions 2 to 6 each only added
//! optional members (groups, typed properties, structures with rotation and
//! group properties, materials, then movers, interactables, `activate`
//! triggers, the environment and object lights), so a document of version
//! N is already a document of version N + 1 and those steps change nothing
//! but the version. Version 7 adds the header and record UUIDs, and
//! replaces `solid` with the collision layers an object `blocks`; see
//! [`crate::scene_migration`].

use crate::kinds::TextLayout;
use serde_json::Value;

use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, MigrationContext, Problem, Scope,
    Unheaded,
};
use crate::{SCENE_VERSION, Scene, SceneDocument, SceneError};
use steelgum_platform::error_chain::ErrorChain;

impl EngineKind for SceneDocument {
    const ID: KindId = crate::SCENE_KIND;
    const VERSION: u32 = SCENE_VERSION;
    const LABEL: &'static str = "Scene";
    const DESCRIPTION: &'static str = "A scene: boxes that block collision layers, with optional behaviors, movers, interactables, lights and materials, the groups that organise them, and the scene's environment.";
    const LOCATION: Location = Location::Scenes;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 6 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        (1..=5)
            .map(|from| Migration {
                from,
                upgrade: only_new_optional_members,
            })
            .chain([Migration {
                from: 6,
                upgrade: crate::scene_migration::upgrade_from_v6,
            }])
            .collect()
    }

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        if let Err(error) = crate::scene_directory::require_scene_folder(context.document) {
            return vec![Problem {
                pointer: String::new(),
                message: ErrorChain(&error).to_string(),
            }];
        }
        match Scene::checked(self.clone()) {
            Ok(_) => Vec::new(),
            Err(SceneError::Problems(problems)) => problems,
            Err(error) => vec![Problem {
                pointer: String::new(),
                message: ErrorChain(&error).to_string(),
            }],
        }
    }

    /// A scene names records and scenes by UUID, never a file: the manifest binds its models.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

/// Versions 2 to 6 each added only optional members, so the document needs
/// no change; the registry raises its version.
fn only_new_optional_members(
    _value: &mut Value,
    _context: &MigrationContext<'_>,
) -> Result<(), String> {
    Ok(())
}

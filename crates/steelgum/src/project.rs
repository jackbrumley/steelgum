//! Project discovery shared by desktop and command-line clients.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use thiserror::Error;

use crate::{gameplay_bindings::GameplayBinding, pause_menu::PauseMenuConfig, review::SceneReview};

#[path = "project_screen.rs"]
mod screen;

pub use screen::{
    HudAnchor, HudBinding, HudLabelDefinition, HudValue, InteractionPrompt, MAX_PROMPT_OFFSET,
    MAX_SCREEN_ELEMENTS, PromptAnchor, ScreenButtonDefinition, ScreenDefinition, ScreenKind,
    prompt_text,
};

#[path = "project_kind.rs"]
mod kind;

#[path = "project_controls.rs"]
mod controls;
use controls::edit_manifest;
pub use controls::{save_day_cycle, save_game_setting, save_input_bindings};

#[cfg(any(test, feature = "test-support"))]
#[path = "project_closure.rs"]
mod closure;
#[cfg(any(test, feature = "test-support"))]
pub use closure::{ClosureError, copy_closure};

pub const MANIFEST_FILE: &str = "steelgum.json";
/// The only `steelgum.json` version this engine reads.
pub const PROJECT_VERSION: u32 = 2;

/// `steelgum.json`, the registered kind `steelgum.project`.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectManifest {
    kind: String,
    version: u32,
    /// The project's identity, minted once as UUIDv7. The format migration
    /// derived the UUIDs of records that existed before it from this one.
    pub uuid: crate::identity::Uuid,
    pub name: String,
    /// The UUID of the scene the game starts in.
    #[schemars(extend("x-steelgum-ref" = "scene"))]
    pub scene: crate::identity::Uuid,
    pub runner: Option<CargoRunner>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundled_runner: Option<BundledRunner>,
    pub assets: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pause_menu: Option<PauseMenuConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screens: Vec<ScreenDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screen_actions: Vec<ScreenActionDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gameplay_bindings: Vec<GameplayBinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub game_settings: Vec<crate::game_settings::GameSetting>,
    /// Typed properties the game reads from scene objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub object_properties: Vec<crate::object_properties::PropertyDefinition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rendering: Option<Arc<crate::rendering::ProjectRendering>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<crate::input::InputConfig>,
    /// The game's ID and the document kinds it defines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<crate::kinds::ProjectGame>,
    /// Game data files that tools may edit through validated patches.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_documents: Vec<crate::documents::DataDocument>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BundledRunner {
    DoorGame,
}

#[derive(Clone, Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScreenActionDefinition {
    pub id: String,
    pub label: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum AuthoredScreen {
    Pause(PauseMenuConfig),
    Custom(ScreenDefinition),
}

#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CargoRunner {
    pub manifest: PathBuf,
    pub binary: String,
}

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("could not read {path}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("could not parse {path}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error("invalid {path}: {reason}")]
    Invalid { path: PathBuf, reason: &'static str },
    #[error("invalid input actions in {path}")]
    Input {
        path: PathBuf,
        source: crate::input::InputMapError,
    },
    #[error("invalid object properties in {path}")]
    ObjectProperties {
        path: PathBuf,
        source: crate::object_properties::PropertyError,
    },
    #[error("invalid {path}: {reason}")]
    Declaration { path: PathBuf, reason: String },
    #[error("could not save {path}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid {path}")]
    Version {
        path: PathBuf,
        source: crate::kinds::KindError,
    },
    #[error("invalid {path}: UUID {uuid} names more than one record")]
    DuplicateUuid {
        path: PathBuf,
        uuid: crate::identity::Uuid,
    },
    #[error(transparent)]
    Kinds(#[from] crate::kinds::EngineKindsError),
    #[error("could not use the starting scene")]
    StartingScene(#[from] crate::review::ReviewError),
    /// Boxed: a scene link error can hold a project error.
    #[error("could not find the project's scenes")]
    Scenes(#[source] Box<crate::scene_links::LinkError>),
    #[error("steelgum.json changed on disk. Reload the project before editing or using history.")]
    Stale,
}

impl ProjectManifest {
    /// Read the folder's project manifest, or return None when it has none.
    pub fn discover(root: &Path) -> Result<Option<Self>, ProjectError> {
        Ok(Self::discover_with_text(root)?.map(|(manifest, _)| manifest))
    }

    /// Read the validated manifest and the exact text used to validate it.
    pub fn discover_with_text(root: &Path) -> Result<Option<(Self, String)>, ProjectError> {
        let path = root.join(MANIFEST_FILE);
        let content = match std::fs::read_to_string(&path) {
            Ok(content) => content,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(ProjectError::Read { path, source }),
        };
        Self::parse(&path, content.as_bytes()).map(|manifest| Some((manifest, content)))
    }

    /// Parse a manifest at the current version and check its rules. An
    /// older manifest is refused with an error naming the upgrade command.
    pub fn parse(path: &Path, content: &[u8]) -> Result<Self, ProjectError> {
        let parse_error = |source| ProjectError::Parse {
            path: path.to_owned(),
            source,
        };
        let value = crate::json_text::parse_value(content).map_err(parse_error)?;
        crate::kinds::engine_kind::<Self>()?
            .require_current(&value)
            .map_err(|source| ProjectError::Version {
                path: path.to_owned(),
                source,
            })?;
        // Deserialize the text, not the value, so errors keep their line.
        let manifest: Self = serde_json::from_slice(content).map_err(parse_error)?;
        manifest.validate(path)?;
        Ok(manifest)
    }

    /// The file of the scene the game starts in, found by its UUID among
    /// the project's scenes.
    pub fn starting_scene(&self, root: &Path) -> Result<PathBuf, crate::scene_links::LinkError> {
        let directory = crate::scene_directory::SceneDirectory::load(root)?;
        directory.starting_scene(self.scene).map(Path::to_owned)
    }

    /// A new manifest for a project a tool creates, with a minted UUID.
    pub fn new(name: String, scene: crate::identity::Uuid) -> Self {
        Self {
            kind: <Self as crate::kinds::EngineKind>::ID.to_owned(),
            version: PROJECT_VERSION,
            uuid: crate::identity::Uuid::mint(),
            name,
            scene,
            runner: None,
            bundled_runner: None,
            assets: None,
            pause_menu: None,
            screens: Vec::new(),
            screen_actions: Vec::new(),
            gameplay_bindings: Vec::new(),
            game_settings: Vec::new(),
            object_properties: Vec::new(),
            rendering: None,
            input: None,
            game: None,
            data_documents: Vec::new(),
        }
    }
}

/// Editable project settings stored in the manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSettings {
    pub name: String,
    /// The starting scene's UUID.
    pub scene: crate::identity::Uuid,
    pub assets: Option<PathBuf>,
}

impl From<&ProjectManifest> for ProjectSettings {
    fn from(manifest: &ProjectManifest) -> Self {
        Self {
            name: manifest.name.clone(),
            scene: manifest.scene,
            assets: manifest.assets.clone(),
        }
    }
}

/// The exact manifest text read and written by an editor operation.
#[derive(Debug)]
pub struct ManifestEditReceipt {
    pub before: String,
    pub after: String,
}

/// Restored settings and the validated starting scene, if that setting changed.
#[derive(Debug)]
pub struct RestoredManifest {
    pub manifest: ProjectManifest,
    pub starting_scene: Option<StartingScene>,
}

/// A new starting scene: the file its UUID names, and its review.
#[derive(Debug)]
pub struct StartingScene {
    pub path: PathBuf,
    pub review: SceneReview,
}

/// Restore a manifest snapshot only if it still matches the reviewed revision.
pub fn restore_project_manifest(
    root: &Path,
    expected: &str,
    replacement: &str,
) -> Result<RestoredManifest, ProjectError> {
    edit_manifest(root, |path, original, previous| {
        if original != expected {
            return Err(ProjectError::Stale);
        }
        let manifest = ProjectManifest::parse(path, replacement.as_bytes())?;
        let starting_scene =
            validate_changed_settings(root, previous, &ProjectSettings::from(&manifest))?;
        Ok((
            replacement.to_owned(),
            RestoredManifest {
                manifest,
                starting_scene,
            },
        ))
    })
    .map(|(restored, _)| restored)
}

fn validate_changed_settings(
    root: &Path,
    manifest: &ProjectManifest,
    settings: &ProjectSettings,
) -> Result<Option<StartingScene>, ProjectError> {
    if settings.assets != manifest.assets
        && let Some(relative) = &settings.assets
        && !resolve_project_path(root, relative)?.is_dir()
    {
        return Err(ProjectError::Invalid {
            path: root.join(relative),
            reason: "expected an assets directory",
        });
    }
    if settings.scene == manifest.scene {
        return Ok(None);
    }
    let scenes = |error| ProjectError::Scenes(Box::new(error));
    let directory = crate::scene_directory::SceneDirectory::load(root).map_err(scenes)?;
    let path = directory.starting_scene(settings.scene).map_err(scenes)?;
    let review = SceneReview::from_git(root, path)?;
    Ok(Some(StartingScene {
        path: path.to_owned(),
        review,
    }))
}

/// Apply settings to the displayed manifest revision, preserving unrelated text.
pub fn save_project_settings(
    root: &Path,
    expected: &str,
    settings: &ProjectSettings,
) -> Result<(Option<StartingScene>, ManifestEditReceipt), ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        if original != expected {
            return Err(ProjectError::Stale);
        }

        #[derive(Deserialize)]
        struct Layout<'a> {
            #[serde(borrow)]
            name: &'a RawValue,
            #[serde(borrow)]
            scene: &'a RawValue,
            #[serde(default, borrow, deserialize_with = "raw_field")]
            assets: Option<&'a RawValue>,
        }

        fn raw_field<'de, D: serde::Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<&'de RawValue>, D::Error> {
            <&RawValue>::deserialize(deserializer).map(Some)
        }

        let parse_error = |source| ProjectError::Parse {
            path: path.to_owned(),
            source,
        };
        let layout: Layout<'_> = serde_json::from_str(original).map_err(parse_error)?;
        let mut replacements = Vec::new();
        let mut replace = |raw: &RawValue, value: String| {
            let raw = raw.get();
            let offset = raw.as_ptr().addr() - original.as_ptr().addr();
            replacements.push((offset..offset + raw.len(), value));
        };
        if settings.name != manifest.name {
            replace(
                layout.name,
                serde_json::to_string(&settings.name).map_err(parse_error)?,
            );
        }
        if settings.scene != manifest.scene {
            replace(
                layout.scene,
                serde_json::to_string(&settings.scene).map_err(parse_error)?,
            );
        }
        let assets_changed = settings.assets != manifest.assets;
        let assets = serde_json::to_string(&settings.assets).map_err(parse_error)?;
        if let Some(raw) = layout.assets.filter(|_| assets_changed) {
            replace(raw, assets.clone());
        }
        replacements.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
        let mut changed = original.to_owned();
        for (range, value) in replacements {
            changed.replace_range(range, &value);
        }
        if assets_changed && layout.assets.is_none() {
            let end = changed.trim_end().len();
            crate::file_edit::append_json(
                &mut changed,
                0..end,
                &format!("\"assets\": {assets}"),
                true,
            );
        }
        let review = validate_changed_settings(root, manifest, settings)?;
        Ok((changed, review))
    })
}

/// Append a screen template to the existing manifest and return its stable ID.
pub fn create_screen(root: &Path) -> Result<(ScreenDefinition, ManifestEditReceipt), ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        let (id, title, button_label) = if manifest.screens.is_empty() {
            ("main-menu".to_owned(), "Main Menu", "Play")
        } else {
            let taken = |id: &str| manifest.screens.iter().any(|screen| screen.id == id);
            let mut number = 2;
            while taken(&format!("screen-{number}")) {
                number += 1;
            }
            (format!("screen-{number}"), "New Screen", "Continue")
        };
        let screen = ScreenDefinition {
            id,
            uuid: crate::identity::Uuid::mint(),
            title: title.into(),
            kind: ScreenKind::Menu,
            buttons: vec![ScreenButtonDefinition {
                id: "primary".into(),
                uuid: crate::identity::Uuid::mint(),
                label: button_label.into(),
                action: None,
                target_screen: None,
            }],
            hud_labels: Vec::new(),
            interaction_prompt: None,
        };
        #[derive(Deserialize)]
        struct ScreenLayout<'a> {
            #[serde(borrow)]
            screens: Option<&'a RawValue>,
        }
        let error = |source| ProjectError::Parse {
            path: path.to_owned(),
            source,
        };
        let layout: ScreenLayout<'_> = serde_json::from_str(original).map_err(error)?;
        let entry = serde_json::to_string(&screen).map_err(error)?;
        let mut changed = original.to_owned();
        if let Some(screens) = layout.screens {
            let list = screens.get();
            let offset = list.as_ptr().addr() - original.as_ptr().addr();
            crate::file_edit::append_json(
                &mut changed,
                offset..offset + list.len(),
                &entry,
                !manifest.screens.is_empty(),
            );
        } else {
            let end = original.trim_end().len();
            crate::file_edit::append_json(
                &mut changed,
                0..end,
                &format!("\"screens\": [{entry}]"),
                true,
            );
        }
        Ok((changed, screen))
    })
}

/// Remove the reviewed screen while preserving unrelated manifest text.
pub fn delete_screen(
    root: &Path,
    expected: &AuthoredScreen,
) -> Result<ManifestEditReceipt, ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        #[derive(Deserialize)]
        struct Layout<'a> {
            #[serde(borrow)]
            pause_menu: Option<&'a RawValue>,
            #[serde(default, borrow)]
            screens: Vec<&'a RawValue>,
        }
        let layout: Layout<'_> =
            serde_json::from_str(original).map_err(|source| ProjectError::Parse {
                path: path.to_owned(),
                source,
            })?;
        let (start, end) = match expected {
            AuthoredScreen::Pause(menu) => {
                if manifest.pause_menu.as_ref() != Some(menu) {
                    return Err(ProjectError::Stale);
                }
                let raw = layout.pause_menu.ok_or(ProjectError::Stale)?.get();
                let value = raw.as_ptr().addr() - original.as_ptr().addr();
                let key = original[..value]
                    .trim_end()
                    .trim_end_matches(':')
                    .trim_end();
                let start = key
                    .strip_suffix('"')
                    .and_then(|key| key.rfind('"'))
                    .ok_or(ProjectError::Stale)?;
                (start, value + raw.len())
            }
            AuthoredScreen::Custom(screen) => {
                let index = manifest
                    .screens
                    .iter()
                    .position(|item| item == screen)
                    .ok_or(ProjectError::Stale)?;
                let raw = layout.screens[index].get();
                let start = raw.as_ptr().addr() - original.as_ptr().addr();
                (start, start + raw.len())
            }
        };
        Ok((crate::file_edit::remove_json(original, start, end), ()))
    })
    .map(|(_, receipt)| receipt)
}

/// Update the declared pause menu while preserving the rest of the manifest text.
pub fn save_pause_menu(
    root: &Path,
    expected: &PauseMenuConfig,
    menu: &PauseMenuConfig,
) -> Result<ManifestEditReceipt, ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        if manifest.pause_menu.as_ref() != Some(expected) {
            return Err(ProjectError::Stale);
        }
        if menu == expected {
            return Ok((original.to_owned(), ()));
        }
        #[derive(Deserialize)]
        struct MenuLayout<'a> {
            #[serde(borrow)]
            pause_menu: &'a RawValue,
        }
        let parse_error = |source| ProjectError::Parse {
            path: path.to_owned(),
            source,
        };
        let layout: MenuLayout<'_> = serde_json::from_str(original).map_err(parse_error)?;
        let previous = layout.pause_menu.get();
        let offset = previous.as_ptr().addr() - original.as_ptr().addr();
        let serialized = serde_json::to_string_pretty(menu).map_err(parse_error)?;
        let before = &original[..offset];
        let line = before.rsplit_once('\n').map_or(before, |(_, line)| line);
        let indent = &line[..line.len() - line.trim_start().len()];
        let mut changed = original.to_owned();
        changed.replace_range(
            offset..offset + previous.len(),
            &serialized.replace('\n', &format!("\n{indent}")),
        );
        Ok((changed, ()))
    })
    .map(|(_, receipt)| receipt)
}

/// Edit one screen without replacing sibling definitions or silently overwriting a stale draft.
pub fn save_screen(
    root: &Path,
    expected: &ScreenDefinition,
    updated: &ScreenDefinition,
) -> Result<ManifestEditReceipt, ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        if expected.id != updated.id || expected.uuid != updated.uuid {
            return Err(ProjectError::Invalid {
                path: path.to_owned(),
                reason: "a screen's ID and UUID are immutable",
            });
        }
        let index = manifest
            .screens
            .iter()
            .position(|screen| screen == expected)
            .ok_or(ProjectError::Stale)?;
        if expected == updated {
            return Ok((original.to_owned(), ()));
        }
        #[derive(Deserialize)]
        struct Layout<'a> {
            #[serde(borrow)]
            screens: Vec<&'a RawValue>,
        }
        let parse_error = |source| ProjectError::Parse {
            path: path.to_owned(),
            source,
        };
        let layout: Layout<'_> = serde_json::from_str(original).map_err(parse_error)?;
        let previous = layout.screens[index].get();
        let offset = previous.as_ptr().addr() - original.as_ptr().addr();
        let serialized = serde_json::to_string(updated).map_err(parse_error)?;
        let mut changed = original.to_owned();
        changed.replace_range(offset..offset + previous.len(), &serialized);
        Ok((changed, ()))
    })
    .map(|(_, receipt)| receipt)
}

pub(crate) fn validate_relative(path: &Path) -> Result<(), ProjectError> {
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(ProjectError::Invalid {
            path: path.to_owned(),
            reason: "expected a path relative to the worktree",
        });
    }
    Ok(())
}

/// Resolve an existing project file and reject symlinks that leave the worktree.
pub fn resolve_project_path(root: &Path, path: &Path) -> Result<PathBuf, ProjectError> {
    validate_relative(path)?;
    let resolved_root = canonicalize(root)?;
    let resolved = canonicalize(&resolved_root.join(path))?;
    if !resolved.starts_with(&resolved_root) {
        return Err(ProjectError::Invalid {
            path: path.to_owned(),
            reason: "path resolves outside the worktree",
        });
    }
    Ok(resolved)
}

fn canonicalize(path: &Path) -> Result<PathBuf, ProjectError> {
    path.canonicalize().map_err(|source| ProjectError::Read {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
#[path = "project_test_manifest.rs"]
pub(crate) mod test_manifest;

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;

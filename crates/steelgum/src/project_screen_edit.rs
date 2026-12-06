//! Edits to the manifest's screens and pause menu: create, change and
//! delete a screen, and declare the pause menu, each preserving the rest of
//! the manifest text and refusing a stale draft.

use std::path::Path;

use serde::Deserialize;
use serde_json::value::RawValue;

use crate::pause_menu::PauseMenuConfig;

use super::{
    AuthoredScreen, ManifestEditReceipt, ProjectError, ScreenButtonDefinition, ScreenDefinition,
    ScreenKind, edit_manifest,
};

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

use super::{
    MANIFEST_FILE, ManifestEditReceipt, ProjectError, ProjectManifest, RawValue,
    resolve_project_path,
};
use crate::{
    day_cycle::DayCycle,
    game_settings::GameSetting,
    input::{Binding, InputMapError},
};
use serde::Serialize;
use std::{collections::BTreeMap, path::Path};

/// Change the day cycle of the scene with the UUID `scene`.
pub fn save_day_cycle(
    root: &Path,
    scene: crate::identity::Uuid,
    expected: &DayCycle,
    updated: &DayCycle,
) -> Result<ManifestEditReceipt, ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        let mut rendering = manifest
            .rendering
            .as_deref()
            .ok_or(ProjectError::Stale)?
            .clone();
        let profile = rendering.scene_index(scene).ok_or(ProjectError::Stale)?;
        let cycle = &mut rendering.scenes[profile].day_cycle;
        if cycle.as_ref() != Some(expected) {
            return Err(ProjectError::Stale);
        }
        if updated == expected {
            return Ok((original.to_owned(), ()));
        }
        *cycle = Some(updated.clone());
        Ok((
            replace_section(path, original, "rendering", &rendering)?,
            (),
        ))
    })
    .map(|(_, receipt)| receipt)
}

pub fn save_game_setting(
    root: &Path,
    expected: &GameSetting,
    value: Option<f32>,
) -> Result<ManifestEditReceipt, ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        let mut settings = manifest.game_settings.clone();
        let setting = settings
            .iter_mut()
            .find(|setting| *setting == expected)
            .ok_or(ProjectError::Stale)?;
        if setting.value == value {
            return Ok((original.to_owned(), ()));
        }
        if value.is_some_and(|value| !(setting.min..=setting.max).contains(&value)) {
            return Err(ProjectError::Invalid {
                path: path.to_owned(),
                reason: "game setting value is outside its range",
            });
        }
        setting.value = value;
        Ok((
            replace_section(path, original, "game_settings", &settings)?,
            (),
        ))
    })
    .map(|(_, receipt)| receipt)
}

/// Replace one action's default bindings in the displayed manifest revision.
///
/// The edit is rejected as stale if the action's bindings on disk no longer
/// match `expected`, and as invalid if the new bindings conflict.
pub fn save_input_bindings(
    root: &Path,
    action: &str,
    expected: &[Binding],
    updated: &[Binding],
) -> Result<ManifestEditReceipt, ProjectError> {
    edit_manifest(root, |path, original, manifest| {
        let invalid = |source| ProjectError::Input {
            path: path.to_owned(),
            source,
        };
        let mut input = manifest
            .input
            .clone()
            .ok_or_else(|| invalid(InputMapError::UnknownActionId(action.to_owned())))?;
        let entry = input
            .actions
            .iter_mut()
            .find(|entry| entry.id == action)
            .ok_or_else(|| invalid(InputMapError::UnknownActionId(action.to_owned())))?;
        if entry.bindings != expected {
            return Err(ProjectError::Stale);
        }
        if updated == expected {
            return Ok((original.to_owned(), ()));
        }
        entry.bindings = updated.to_vec();
        input.validate().map_err(invalid)?;
        Ok((replace_section(path, original, "input", &input)?, ()))
    })
    .map(|(_, receipt)| receipt)
}

fn replace_section(
    path: &Path,
    original: &str,
    key: &str,
    value: &impl Serialize,
) -> Result<String, ProjectError> {
    let parse_error = |source| ProjectError::Parse {
        path: path.to_owned(),
        source,
    };
    let sections =
        serde_json::from_str::<BTreeMap<String, &RawValue>>(original).map_err(parse_error)?;
    let old = sections.get(key).ok_or(ProjectError::Stale)?.get();
    let offset = old.as_ptr() as usize - original.as_ptr() as usize;
    let before = &original[..offset];
    let line = before.rsplit_once('\n').map_or(before, |(_, line)| line);
    let indent = &line[..line.len() - line.trim_start().len()];
    let serialized = serde_json::to_string_pretty(value).map_err(parse_error)?;
    let mut changed = original.to_owned();
    changed.replace_range(
        offset..offset + old.len(),
        &serialized.replace('\n', &format!("\n{indent}")),
    );
    Ok(changed)
}

pub(super) fn edit_manifest<T>(
    root: &Path,
    edit: impl FnOnce(&Path, &str, &ProjectManifest) -> Result<(String, T), ProjectError>,
) -> Result<(T, ManifestEditReceipt), ProjectError> {
    let relative = Path::new(MANIFEST_FILE);
    let requested = root.join(relative);
    let path = resolve_project_path(root, relative)?;
    let original = std::fs::read_to_string(&path).map_err(|source| ProjectError::Read {
        path: path.clone(),
        source,
    })?;
    let manifest = ProjectManifest::parse(&path, original.as_bytes())?;
    let (changed, result) = edit(&path, &original, &manifest)?;
    if changed != original {
        ProjectManifest::parse(&path, changed.as_bytes())?;
        if !crate::file_edit::replace_unchanged(
            &requested,
            &path,
            original.as_bytes(),
            changed.as_bytes(),
        )
        .map_err(|source| ProjectError::Write { path, source })?
        {
            return Err(ProjectError::Stale);
        }
    }
    Ok((
        result,
        ManifestEditReceipt {
            before: original,
            after: changed,
        },
    ))
}

//! The character profiles a run uses: the project's `steelgum.character-profile`
//! documents by `data_documents` ID, and the game's defaults for IDs the
//! project does not list. Each profile's input actions are resolved once
//! against the input map in effect.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bevy::prelude::*;
use steelgum::character::{CharacterProfile, FreeLook, Jump, Look};
use steelgum::input::{ActionId, InputMap};

/// A profile and the input actions it names, resolved.
#[derive(Clone, Debug)]
pub(super) struct LoadedProfile {
    pub profile: Arc<CharacterProfile>,
    pub controls: Controls,
    /// The project-relative file, or `None` for a game default.
    pub path: Option<PathBuf>,
}

/// A profile's input actions as handles.
#[derive(Clone, Debug)]
pub(super) struct Controls {
    pub forward: ActionId,
    pub back: ActionId,
    pub left: ActionId,
    pub right: ActionId,
    pub jump: Option<ActionId>,
    /// Each toggled stance with its action.
    pub stances: Vec<(String, ActionId)>,
    /// Each held tier with its action, in the profile's tier order.
    pub tiers: Vec<(String, ActionId)>,
    /// Each lockable tier with the actions that lock it while any is held.
    pub tier_locks: Vec<(String, Vec<ActionId>)>,
    /// Each stamina drain with the actions that hold it while all are held.
    pub drains: Vec<(String, Vec<ActionId>)>,
    /// The action that turns only the head while held, if the look has one.
    pub free_look: Option<ActionId>,
}

impl Controls {
    /// The actions whose presses are latched between fixed ticks.
    pub fn presses(&self) -> impl Iterator<Item = ActionId> + '_ {
        self.jump
            .iter()
            .copied()
            .chain(self.stances.iter().map(|(_, action)| *action))
    }
}

/// The character profiles of the run, by ID.
#[derive(Resource, Debug)]
pub struct CharacterProfiles {
    profiles: BTreeMap<String, LoadedProfile>,
}

impl CharacterProfiles {
    /// The project's profiles, then the game's defaults for IDs it lacks.
    /// Every profile's actions must be in `map`.
    pub(super) fn load(
        root: Option<&Path>,
        defaults: &BTreeMap<String, CharacterProfile>,
        map: Option<&InputMap>,
    ) -> Result<Self, String> {
        let mut profiles = BTreeMap::new();
        let listed = match root {
            Some(root) => steelgum::character::load_profiles(root)?,
            None => Vec::new(),
        };
        for listed in listed {
            let loaded = resolve(listed.profile, Some(listed.path), map)?;
            profiles.insert(listed.id, loaded);
        }
        for (id, profile) in defaults {
            if profiles.contains_key(id) {
                continue;
            }
            steelgum_platform::log::info(format_args!(
                "Character profile {id:?}: the project lists none, so the game's own profile is used"
            ));
            profiles.insert(id.clone(), resolve(profile.clone(), None, map)?);
        }
        Ok(Self { profiles })
    }

    /// A profile by its `data_documents` ID.
    pub fn get(&self, id: &str) -> Option<&CharacterProfile> {
        self.profiles.get(id).map(|loaded| &*loaded.profile)
    }

    pub(super) fn loaded(&self, id: &str) -> Option<&LoadedProfile> {
        self.profiles.get(id)
    }

    /// Replace the profiles read from `path` with an edited document. The
    /// edit is refused, and the last valid profile kept, when it names an
    /// action the input map lacks. Returns the IDs that changed.
    pub(super) fn replace(
        &mut self,
        path: &Path,
        profile: &CharacterProfile,
        map: Option<&InputMap>,
    ) -> Result<Vec<String>, String> {
        let mut changed = Vec::new();
        for (id, loaded) in &mut self.profiles {
            if loaded.path.as_deref() != Some(path) {
                continue;
            }
            *loaded = resolve(profile.clone(), Some(path.to_owned()), map)?;
            changed.push(id.clone());
        }
        Ok(changed)
    }
}

fn resolve(
    profile: CharacterProfile,
    path: Option<PathBuf>,
    map: Option<&InputMap>,
) -> Result<LoadedProfile, String> {
    let shown = path.as_deref().map_or_else(
        || "the game's character profile".to_owned(),
        |path| path.display().to_string(),
    );
    let map = map.ok_or_else(|| {
        format!("{shown}: characters are driven by input actions, but the project and the game declare none")
    })?;
    let action = |pointer: &str, id: &str| {
        map.action_by_label(id).map_err(|_| {
            format!("{shown}: {pointer}: {id:?} is not one of the input actions in effect")
        })
    };
    let controls = &profile.controls;
    let named = |group: &str, map_of: &BTreeMap<String, String>, order: Vec<&str>| {
        order
            .into_iter()
            .filter_map(|id| map_of.get(id).map(|name| (id, name)))
            .map(|(id, name)| {
                action(&format!("/controls/{group}/{id}"), name)
                    .map(|action| (id.to_owned(), action))
            })
            .collect::<Result<Vec<_>, String>>()
    };
    let stance_order = profile
        .stances
        .iter()
        .map(|stance| stance.id.as_str())
        .collect();
    let tier_order = profile.tiers.iter().map(|tier| tier.id.as_str()).collect();
    let all = |pointer: String, ids: &[String]| {
        ids.iter()
            .enumerate()
            .map(|(index, id)| action(&format!("{pointer}/{index}"), id))
            .collect::<Result<Vec<_>, String>>()
    };
    let tier_locks = controls
        .tier_locks
        .iter()
        .map(|(tier, ids)| {
            all(format!("/controls/tier_locks/{tier}"), ids).map(|actions| (tier.clone(), actions))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let drains = profile
        .drains
        .iter()
        .enumerate()
        .map(|(index, drain)| {
            all(format!("/drains/{index}/actions"), &drain.actions)
                .map(|actions| (drain.id.clone(), actions))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let resolved = Controls {
        forward: action("/controls/forward", &controls.forward)?,
        back: action("/controls/back", &controls.back)?,
        left: action("/controls/left", &controls.left)?,
        right: action("/controls/right", &controls.right)?,
        jump: match &profile.jump {
            Jump::None => None,
            Jump::Impulse { action: id, .. } => Some(action("/jump/action", id)?),
        },
        stances: named("stances", &controls.stances, stance_order)?,
        tiers: named("tiers", &controls.tiers, tier_order)?,
        tier_locks,
        drains,
        free_look: match &profile.look {
            Look::Free {
                free_look: FreeLook::Held { action: id, .. },
                ..
            } => Some(action("/look/free_look/action", id)?),
            Look::Fixed
            | Look::Free {
                free_look: FreeLook::None,
                ..
            } => None,
        },
    };
    Ok(LoadedProfile {
        profile: Arc::new(profile),
        controls: resolved,
        path,
    })
}

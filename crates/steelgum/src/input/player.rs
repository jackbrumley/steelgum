//! The player's binding changes, stored in a settings file outside the project.
//!
//! The file is the per-user kind `steelgum.player-bindings`. Version 1
//! stored `version` without `kind` and only binding texts; version 2 carries
//! the full header and gives each changed action its bindings and its
//! [`BindingMode`].
//! [`PlayerBindings::load`] upgrades an older file and writes it back.

use crate::kinds::TextLayout;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

use super::{ActionId, Binding, BindingError, InputMap, InputMapError};
use crate::identity::Uuid;
use crate::kinds::per_user::{self, PerUserError};
use crate::kinds::{
    EngineKind, EngineKindsError, KindContext, KindId, Location, Migration, MigrationContext,
    Problem, Scope, Unheaded,
};

/// The record kind input action UUIDs derive with, as `steelgum.json`'s.
const INPUT_ACTION_RECORD: &str = "input_action";

/// Bindings the player changed, keyed by the action's UUID. Actions not
/// listed use the project's defaults: their authored bindings and mode.
///
/// Bindings stay as text here so one unreadable entry, for example after a
/// game update removed an action, does not discard the rest of the file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayerBindings {
    kind: String,
    version: u32,
    /// The player's choice for each changed action, keyed by its `uuid`.
    #[schemars(extend("propertyNames" = {"type": "string", "format": "uuid", "minLength": 36, "maxLength": 36, "x-steelgum-ref": "input_action"}))]
    pub actions: BTreeMap<Uuid, PlayerAction>,
}

/// One action as the player set it up. It replaces the action's authored
/// bindings and mode; this is the one place a player's mode overrides the
/// project's, in [`InputMap::apply_player_bindings`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlayerAction {
    /// Binding texts such as `"Ctrl+Space"`. An empty list unbinds the action.
    #[schemars(length(max = 4))]
    pub bindings: Vec<String>,
    pub mode: BindingMode,
}

/// How an action's bindings press it.
///
/// A toggled action reads as held from one press until the next, so every
/// reader of action state (movement rules, routes, published state) treats
/// it as held. The input context losing the action, losing window focus or
/// a game releasing it, for example on a suspend or a death, ends it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum BindingMode {
    /// Pressed while a binding is held.
    Hold,
    /// Each press switches the action on or off.
    Toggle,
}

impl Default for PlayerBindings {
    fn default() -> Self {
        Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            actions: BTreeMap::new(),
        }
    }
}

impl EngineKind for PlayerBindings {
    const ID: KindId = KindId::new("steelgum.player-bindings");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Player bindings";
    const DESCRIPTION: &'static str = "The keys and buttons a player rebound in a game, saved outside the project. Actions it does not list keep the project's defaults.";
    const LOCATION: Location = Location::UserState("the game's per-user settings folder");
    const SCOPE: Scope = Scope::PerUser;
    const UNHEADED: Unheaded = Unheaded::VersionOnly { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: upgrade_from_v1,
        }]
    }

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        Vec::new()
    }

    /// Player bindings are per-user state and name no project file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

/// The arguments of [`SET_MODE_COMMAND`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetModeRequest {
    /// The input action's ID, such as `"aim"`.
    pub action: String,
    pub mode: BindingMode,
}

/// The runner command that holds or toggles an input action for one
/// session, so a playtest route or an agent can play with a player's
/// choice. It changes no file.
pub const SET_MODE_COMMAND: crate::declaration::CommandKey<SetModeRequest> =
    crate::declaration::CommandKey::new(
        "input-set-mode",
        "Hold or toggle an input action for this session, as a player's bindings can.",
    );

/// Version 1 to 2: key each entry by the UUID the project upgrade gave the
/// action its label named, `steelgum/input_action/LABEL`, and hold it as
/// version 1 always did.
fn upgrade_from_v1(value: &mut Value, context: &MigrationContext<'_>) -> Result<(), String> {
    let project = context.project()?;
    let actions = value
        .get_mut("actions")
        .and_then(Value::as_object_mut)
        .ok_or("/actions is not an object")?;
    let keyed: Map<String, Value> = std::mem::take(actions)
        .into_iter()
        .map(|(label, texts)| {
            let uuid = Uuid::derive(project, INPUT_ACTION_RECORD, None, &label);
            let entry = serde_json::json!({"bindings": texts, "mode": "hold"});
            (uuid.to_string(), entry)
        })
        .collect();
    *actions = keyed;
    Ok(())
}

#[derive(Debug, Error)]
pub enum PlayerBindingsError {
    #[error("could not read player bindings {path}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("could not parse player bindings {path}")]
    Parse {
        path: PathBuf,
        source: serde_json::Error,
    },
    #[error(
        "game ID {0:?} cannot name a bindings folder; use lower-case letters, digits and hyphens"
    )]
    GameId(String),
    #[error("no configuration folder for {game}'s player bindings")]
    Folder {
        game: String,
        source: steelgum_platform::user_folders::FolderError,
    },
    #[error(transparent)]
    Kinds(#[from] EngineKindsError),
    #[error(transparent)]
    File(#[from] PerUserError),
    #[error("could not save player bindings {path}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// A saved change that could not be applied. The action keeps its default.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum PlayerBindingIssue {
    #[error("player bindings name unknown action {0}")]
    UnknownAction(Uuid),
    #[error("player bindings for {action:?} were ignored: {error}")]
    InvalidBinding { action: String, error: BindingError },
    #[error("player bindings for {action:?} were ignored: {error}")]
    Rejected {
        action: String,
        error: InputMapError,
    },
}

/// The file that holds a player's bindings for one game.
pub const PLAYER_BINDINGS_FILE: &str = "input.json";

impl PlayerBindings {
    /// Where a game keeps its player's bindings: `input.json` in the game's
    /// own per-user configuration folder, such as
    /// `~/.config/groundsector/input.json`. `game` is the game's ID, a file
    /// stem of lower-case letters, digits and hyphens.
    pub fn path_for_game(game: &str) -> Result<PathBuf, PlayerBindingsError> {
        if !crate::identity::valid_file_stem(game) {
            return Err(PlayerBindingsError::GameId(game.to_owned()));
        }
        steelgum_platform::user_folders::game_config(game)
            .map(|folder| folder.join(PLAYER_BINDINGS_FILE))
            .map_err(|source| PlayerBindingsError::Folder {
                game: game.to_owned(),
                source,
            })
    }

    /// Read saved bindings for the game of the project `project`, or `None`
    /// if the player has not changed any yet. An older file is upgraded and
    /// written back, and the notice says so.
    pub fn load(
        path: &Path,
        project: Uuid,
    ) -> Result<Option<per_user::Loaded<Self>>, PlayerBindingsError> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(PlayerBindingsError::Read {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        Self::parse(path, &text, project).map(Some)
    }

    /// Read the bindings `text` stored at `path`, upgrading an older version
    /// and writing it back.
    pub fn parse(
        path: &Path,
        text: &str,
        project: Uuid,
    ) -> Result<per_user::Loaded<Self>, PlayerBindingsError> {
        let value = crate::json_text::parse_value(text.as_bytes()).map_err(|source| {
            PlayerBindingsError::Parse {
                path: path.to_owned(),
                source,
            }
        })?;
        let kind = crate::kinds::engine_kind::<Self>()?;
        Ok(per_user::load_in_project(
            kind,
            path,
            value,
            project,
            Self::encode,
        )?)
    }

    fn encode(&self) -> serde_json::Result<Vec<u8>> {
        let mut text = serde_json::to_vec_pretty(self)?;
        text.push(b'\n');
        Ok(text)
    }

    /// Write the file atomically, creating its folder if needed.
    pub fn save(&self, path: &Path) -> Result<(), PlayerBindingsError> {
        let text = self.encode().map_err(|source| PlayerBindingsError::Parse {
            path: path.to_owned(),
            source,
        })?;
        crate::file_edit::replace_local_state(path, &text).map_err(|source| {
            PlayerBindingsError::Write {
                path: path.to_owned(),
                source,
            }
        })
    }
}

impl InputMap {
    /// Start from the authored defaults and apply the player's changes.
    /// A saved entry's mode replaces the project's for that action; an
    /// action the file does not list keeps its authored mode.
    ///
    /// Changes are applied together, so a player can swap two keys. A change
    /// that names an unknown action, cannot be parsed or still conflicts is
    /// skipped and reported, and that action keeps its default.
    pub fn apply_player_bindings(&mut self, player: &PlayerBindings) -> Vec<PlayerBindingIssue> {
        for index in 0..self.bindings.len() {
            self.reset(ActionId(index));
        }
        let mut issues = Vec::new();
        let mut changed = Vec::new();
        for (uuid, saved) in &player.actions {
            let Ok(action) = self.action_by_uuid(*uuid) else {
                issues.push(PlayerBindingIssue::UnknownAction(*uuid));
                continue;
            };
            let id = self.authored.actions[action.0].id.clone();
            match saved.bindings.iter().map(|text| text.parse()).collect() {
                Ok(bindings) => {
                    self.bindings[action.0] = bindings;
                    self.modes[action.0] = saved.mode;
                    changed.push(action.0);
                }
                Err(error) => issues.push(PlayerBindingIssue::InvalidBinding { action: id, error }),
            }
        }
        // Each pass reverts one change, so this ends once no change conflicts.
        while let Some((position, error)) = changed
            .iter()
            .enumerate()
            .find_map(|(position, &index)| self.check_action(index).err().map(|e| (position, e)))
        {
            let index = changed.remove(position);
            self.reset(ActionId(index));
            issues.push(PlayerBindingIssue::Rejected {
                action: self.authored.actions[index].id.clone(),
                error,
            });
        }
        issues
    }

    /// The player's changes from the authored defaults, ready to save.
    pub fn player_bindings(&self) -> PlayerBindings {
        let actions = self
            .actions()
            .filter(|(action, _)| !self.is_default(*action))
            .map(|(action, authored)| {
                let bindings = self
                    .bindings(action)
                    .iter()
                    .map(Binding::to_string)
                    .collect();
                let mode = self.binding_mode(action);
                (authored.uuid, PlayerAction { bindings, mode })
            })
            .collect();
        PlayerBindings {
            actions,
            ..PlayerBindings::default()
        }
    }

    /// How the action's bindings press it, including the player's choice.
    pub fn binding_mode(&self, action: ActionId) -> BindingMode {
        self.modes[action.0]
    }

    /// Choose how the action's bindings press it. It applies from the next
    /// [`super::ActionState::update`].
    pub fn set_binding_mode(&mut self, action: ActionId, mode: BindingMode) {
        self.modes[action.0] = mode;
    }
}

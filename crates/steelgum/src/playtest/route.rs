//! The playtest route file: the registered kind `steelgum.playtest-route`
//! and the fields of a route Steelgum reads. The game's runner owns the rest.
//!
//! Routes are authored project data in `playtests/`. Version 1 stored
//! neither `kind` nor `version`; version 2 carries the full header. A route
//! at an older version is refused with an error naming
//! `steelgum --upgrade-project`.
//!
//! The scene and object fields still name scenes by path and objects by
//! label. The identity migration (step F6 of `docs/data-formats.md`) turns
//! them into UUID references once scenes and objects have UUIDs (step F1).

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{PlaytestError, ROUTE_DIRECTORY};
use crate::kinds::{
    EngineKind, KindContext, Location, Migration, Problem, Scope, Unheaded, engine_kind,
};

/// A playtest route: the scene it starts in and what it expects. Every
/// other field belongs to the game's runner, such as a scripted route's
/// `steps` and `expect`.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteInfo {
    kind: String,
    version: u32,
    /// The project-relative scene the route starts in. Without it, the
    /// route plays `scenes/` and the route's file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
    /// The trigger a door route must fire, named with `expected_door`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expected_trigger: String,
    /// The door the expected trigger must open.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub expected_door: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expected_transitions: Vec<RouteTransition>,
    /// A scripted route that asks for a state timeline gets the larger report limit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trace_state: bool,
    /// A scripted route's steps, for the expectations they hold.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<RouteStepInfo>,
    /// A scripted route's own expectations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<RouteExpectation>,
}

/// A scripted route step. The runner owns its other fields.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteStepInfo {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub expect: Vec<RouteExpectation>,
}

/// The object and scene a scripted route's expectation names. The runner
/// owns its other fields.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteExpectation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<PathBuf>,
}

/// One declared transition: the exit crossed in `from` and the arrival
/// marker it lands on in `to`. The runner owns its other fields.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteTransition {
    pub from: PathBuf,
    pub to: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival: Option<String>,
}

impl EngineKind for RouteInfo {
    const ID: &'static str = "steelgum.playtest-route";
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Playtest route";
    const DESCRIPTION: &'static str = "A scripted playtest a game's runner plays headlessly: the scene it starts in, its steps and what it expects. The game's runner owns every field this schema does not list.";
    const LOCATION: Location = Location::Folder(ROUTE_DIRECTORY);
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };

    fn migrations() -> Vec<Migration> {
        // Version 2 adds only the header the registry writes.
        vec![Migration {
            from: 1,
            upgrade: |_, _| Ok(()),
        }]
    }

    fn check(&self, context: &KindContext<'_>) -> Vec<Problem> {
        match self.door_pair(context.document) {
            Ok(()) => Vec::new(),
            Err(message) => vec![Problem {
                pointer: "/expected_door".into(),
                message,
            }],
        }
    }

    /// A route names scenes by UUID, and every scene is read already; it names no other file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

impl RouteInfo {
    /// Read a route file's text: a current header, then the fields
    /// Steelgum reads. An older route names the upgrade command.
    pub(crate) fn parse(route: &Path, text: &str) -> Result<Self, PlaytestError> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|source| PlaytestError::Parse {
                path: route.to_owned(),
                source,
            })?;
        let format = |source| PlaytestError::Format {
            path: route.to_owned(),
            source,
        };
        engine_kind::<Self>()?
            .require_current(&value)
            .map_err(format)?;
        let info: Self = serde_json::from_value(value).map_err(|source| PlaytestError::Parse {
            path: route.to_owned(),
            source,
        })?;
        info.door_pair(route).map_err(PlaytestError::Invalid)?;
        Ok(info)
    }

    /// A door route names its trigger and its door together.
    fn door_pair(&self, route: &Path) -> Result<(), String> {
        if self.expected_trigger.is_empty() == self.expected_door.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "{} must declare both expected_trigger and expected_door together",
                route.display()
            ))
        }
    }

    /// The scene a play of `route` starts in: its `scene`, or `scenes/` and
    /// the route's file name.
    pub(crate) fn start(&self, route: &Path) -> Result<PathBuf, PlaytestError> {
        match &self.scene {
            Some(scene) => Ok(scene.clone()),
            None => {
                Ok(Path::new("scenes").join(route.file_name().ok_or_else(|| {
                    PlaytestError::Invalid("Playtest route has no filename".into())
                })?))
            }
        }
    }

    /// Every expectation of a scripted route with its JSON Pointer: each
    /// step's, then the route's own.
    pub(crate) fn expectations(&self) -> impl Iterator<Item = (String, &RouteExpectation)> {
        let steps = self.steps.iter().enumerate().flat_map(|(step, entry)| {
            (entry.expect.iter().enumerate())
                .map(move |(at, expectation)| (format!("/steps/{step}/expect/{at}"), expectation))
        });
        steps.chain(
            (self.expect.iter().enumerate())
                .map(|(at, expectation)| (format!("/expect/{at}"), expectation)),
        )
    }

    /// The scenes a play of `route` starts from: its own scene and the
    /// scenes its `expected_transitions` name. [`LinkedScenes::reachable`]
    /// adds every scene their exits lead to.
    ///
    /// [`LinkedScenes::reachable`]: crate::scene_links::LinkedScenes::reachable
    pub(crate) fn seeds(&self, route: &Path) -> Result<Vec<PathBuf>, PlaytestError> {
        let mut seeds = vec![self.start(route)?];
        for transition in &self.expected_transitions {
            seeds.extend([transition.from.clone(), transition.to.clone()]);
        }
        Ok(seeds)
    }
}

/// Check a route file's header and return its body without it, for a
/// parser of the game-owned fields such as a scripted route.
pub fn route_body(route: &Path, text: &str) -> Result<serde_json::Value, PlaytestError> {
    let mut value: serde_json::Value =
        serde_json::from_str(text).map_err(|source| PlaytestError::Parse {
            path: route.to_owned(),
            source,
        })?;
    engine_kind::<RouteInfo>()?
        .require_current(&value)
        .map_err(|source| PlaytestError::Format {
            path: route.to_owned(),
            source,
        })?;
    if let Some(object) = value.as_object_mut() {
        object.remove(crate::kinds::header::KIND_FIELD);
        object.remove(crate::kinds::header::VERSION_FIELD);
    }
    Ok(value)
}

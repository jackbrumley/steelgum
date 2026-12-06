//! The playtest route file: the registered kind `steelgum.playtest-route`
//! and the fields of a route Steelgum reads. The game's runner owns the rest.
//!
//! Routes are authored project data in `playtests/`. Version 1 stored
//! neither `kind` nor `version`; version 2 carries the full header. A route
//! at an older version is refused with an error naming
//! `steelgum --upgrade-project`.
//!
//! Version 2 also stores every scene and object the route names as a UUID.
//! The migration from version 1 derives them from the project UUID and the
//! paths and labels they replace: a scene from its path, an object from its
//! label in the scene it belongs to. A transition's exit belongs to its
//! `from` scene and its arrival to its `to` scene; an expectation's object
//! to the expectation's `scene`; every other object to the route's start
//! scene. [`super::RouteNames`] turns the UUIDs back into paths and labels
//! for a run.

use crate::kinds::TextLayout;
use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{PlaytestError, ROUTE_DIRECTORY};
use crate::identity::Uuid;
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, Problem, Scope, Unheaded, engine_kind,
};
use crate::references::RefKind;
use crate::scene_directory::SceneDirectory;

/// A playtest route: the scene it starts in and what it expects. Every
/// other field belongs to the game's runner, such as a scripted route's
/// `steps` and `expect`.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteInfo {
    kind: String,
    version: u32,
    /// The UUID of the scene the route starts in. Without it, the route
    /// plays `scenes/` and the route's file name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "scene"))]
    pub scene: Option<Uuid>,
    /// The UUID of the trigger a door route must fire, named with
    /// `expected_door`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "object"))]
    pub expected_trigger: Option<Uuid>,
    /// The UUID of the door the expected trigger must open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "object"))]
    pub expected_door: Option<Uuid>,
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

/// The object and scene a scripted route's expectation names, by UUID.
/// The runner owns its other fields.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteExpectation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "object"))]
    pub object: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "scene"))]
    pub scene: Option<Uuid>,
}

/// One declared transition: the exit crossed in `from` and the arrival
/// marker it lands on in `to`, all by UUID. The runner owns its other
/// fields.
#[derive(Deserialize, JsonSchema, Serialize)]
pub(crate) struct RouteTransition {
    #[schemars(extend("x-steelgum-ref" = "scene"))]
    pub from: Uuid,
    #[schemars(extend("x-steelgum-ref" = "scene"))]
    pub to: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "object"))]
    pub exit: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-steelgum-ref" = "object"))]
    pub arrival: Option<Uuid>,
}

impl EngineKind for RouteInfo {
    const ID: KindId = KindId::new("steelgum.playtest-route");
    const VERSION: u32 = 2;
    const LABEL: &'static str = "Playtest route";
    const DESCRIPTION: &'static str = "A scripted playtest a game's runner plays headlessly: the scene it starts in, its steps and what it expects. The game's runner owns every field this schema does not list.";
    const LOCATION: Location = Location::Folder(ROUTE_DIRECTORY);
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::Bare { through: 1 };
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: super::route_migration::upgrade_from_v1,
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
        let value = crate::json_text::parse_value(text.as_bytes()).map_err(|source| {
            PlaytestError::Parse {
                path: route.to_owned(),
                source,
            }
        })?;
        Self::read(route, value)
    }

    /// Read a route's parsed JSON: a current header, then the fields
    /// Steelgum reads.
    pub(crate) fn read(route: &Path, value: serde_json::Value) -> Result<Self, PlaytestError> {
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
        if self.expected_trigger.is_none() == self.expected_door.is_none() {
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
    pub(crate) fn start(
        &self,
        route: &Path,
        scenes: &SceneDirectory,
    ) -> Result<PathBuf, PlaytestError> {
        match self.scene {
            Some(scene) => Ok(scenes.resolve(scene)?.to_owned()),
            None => default_start(route),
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

    /// Every scene and object the route names, with its JSON Pointer, in
    /// one order: the start scene, the expected trigger and door, each
    /// expectation's scene and object, then each transition's scenes, exit
    /// and arrival. This is the one list of a route's reference fields: the
    /// reference scan and [`super::retarget`] both read it.
    pub(crate) fn references(&self) -> Vec<RouteReference> {
        let mut found = Vec::new();
        let scene = |pointer: String, uuid: Uuid, kind: RefKind| RouteReference {
            pointer,
            uuid,
            kind,
            target: RouteTarget::Scene,
        };
        let object =
            |pointer: String, uuid: Uuid, kind: RefKind, within: Option<Uuid>| RouteReference {
                pointer,
                uuid,
                kind,
                target: RouteTarget::Object { within },
            };
        if let Some(uuid) = self.scene {
            found.push(scene("/scene".into(), uuid, RefKind::PlaytestScene));
        }
        for (field, uuid) in [
            ("expected_trigger", self.expected_trigger),
            ("expected_door", self.expected_door),
        ] {
            if let Some(uuid) = uuid {
                found.push(object(
                    format!("/{field}"),
                    uuid,
                    RefKind::PlaytestObject,
                    None,
                ));
            }
        }
        for (base, expectation) in self.expectations() {
            if let Some(uuid) = expectation.scene {
                found.push(scene(
                    format!("{base}/scene"),
                    uuid,
                    RefKind::PlaytestExpectScene,
                ));
            }
            if let Some(uuid) = expectation.object {
                found.push(object(
                    format!("{base}/object"),
                    uuid,
                    RefKind::PlaytestExpectObject,
                    expectation.scene,
                ));
            }
        }
        for (at, transition) in self.expected_transitions.iter().enumerate() {
            let base = format!("/expected_transitions/{at}");
            for (field, uuid) in [("from", transition.from), ("to", transition.to)] {
                found.push(scene(
                    format!("{base}/{field}"),
                    uuid,
                    RefKind::PlaytestTransitionScene,
                ));
            }
            if let Some(uuid) = transition.exit {
                found.push(object(
                    format!("{base}/exit"),
                    uuid,
                    RefKind::PlaytestExit,
                    Some(transition.from),
                ));
            }
            if let Some(uuid) = transition.arrival {
                found.push(object(
                    format!("{base}/arrival"),
                    uuid,
                    RefKind::PlaytestArrival,
                    Some(transition.to),
                ));
            }
        }
        found
    }

    /// The scenes a play of `route` starts from: its own scene and the
    /// scenes its `expected_transitions` name. [`LinkedScenes::reachable`]
    /// adds every scene their exits lead to.
    ///
    /// [`LinkedScenes::reachable`]: crate::scene_links::LinkedScenes::reachable
    pub(crate) fn seeds(
        &self,
        route: &Path,
        scenes: &SceneDirectory,
    ) -> Result<Vec<PathBuf>, PlaytestError> {
        let mut seeds = vec![self.start(route, scenes)?];
        for transition in &self.expected_transitions {
            for scene in [transition.from, transition.to] {
                seeds.push(scenes.resolve(scene)?.to_owned());
            }
        }
        Ok(seeds)
    }
}

/// One scene or object a route names.
pub(crate) struct RouteReference {
    /// Where the route stores it.
    pub pointer: String,
    pub uuid: Uuid,
    pub kind: RefKind,
    pub target: RouteTarget,
}

/// What a route reference names.
#[derive(Clone, Copy)]
pub(crate) enum RouteTarget {
    Scene,
    /// An object or group: in the scene `within`, when the field names its
    /// scene, and otherwise in any scene the route reaches.
    Object {
        within: Option<Uuid>,
    },
}

/// The scene a route without a `scene` starts in: `scenes/` and the
/// route's file name.
pub(crate) fn default_start(route: &Path) -> Result<PathBuf, PlaytestError> {
    let name = route
        .file_name()
        .ok_or_else(|| PlaytestError::Invalid("Playtest route has no filename".into()))?;
    Ok(Path::new(crate::scene_directory::SCENE_FOLDER).join(name))
}

/// Check a route file's header and return its body without it, for a
/// parser of the game-owned fields such as a scripted route.
pub fn route_body(route: &Path, text: &str) -> Result<serde_json::Value, PlaytestError> {
    let mut value =
        crate::json_text::parse_value(text.as_bytes()).map_err(|source| PlaytestError::Parse {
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

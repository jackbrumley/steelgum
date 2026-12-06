//! An expectation's scene and object as a running game names them.

use std::path::Path;

use super::Expectation;
use crate::playtest::RouteNames;
use crate::telemetry::SceneEvent;

/// An expectation's scene and object as the game reports them: a path
/// and a label. A UUID no scene file has names nothing, so no event
/// matches it; [`ScriptedRoute::name_problems`] reports it before a run.
pub(super) struct Named<'a> {
    /// The expectation's own scene, by path.
    scene: Option<Option<&'a Path>>,
    /// The expectation's object: its scene and label.
    pub(super) object: Option<(&'a Path, &'a str)>,
    /// Whether the expectation names an object that no scene defines.
    unknown_object: bool,
}

impl<'a> Named<'a> {
    pub(super) fn new(expectation: &Expectation, names: &'a RouteNames) -> Self {
        let object = expectation.object.map(|uuid| names.object(uuid).ok());
        Self {
            scene: expectation.scene.map(|uuid| names.scene(uuid).ok()),
            object: object.flatten(),
            unknown_object: object.is_some_and(|found| found.is_none()),
        }
    }

    /// The scene to report: the expectation's own, or its object's.
    pub(super) fn scene(&self) -> Option<&'a Path> {
        match self.scene {
            Some(scene) => scene,
            None => self.object.map(|(scene, _)| scene),
        }
    }

    pub(super) fn matches(&self, event: &SceneEvent) -> bool {
        if self.unknown_object {
            return false;
        }
        let object = self.object.is_none_or(|(scene, label)| {
            event.scene == scene && event.object.as_deref() == Some(label)
        });
        let scene = match self.scene {
            None => true,
            Some(Some(scene)) => event.scene == scene,
            Some(None) => false,
        };
        object && scene
    }
}

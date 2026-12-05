//! Authored render settings shared by the game and editor without a renderer dependency.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    Scene, identity,
    project::{ProjectError, validate_relative},
};

pub mod material;
pub mod model;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRendering {
    pub environment: RenderEnvironment,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub editor_only_objects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scenes: Vec<SceneRendering>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RenderEnvironment {
    pub background: [u8; 3],
    #[serde(default = "white", skip_serializing_if = "is_white")]
    pub sun_color: [u8; 3],
    pub ambient_brightness: f32,
    pub sun_illuminance: f32,
    /// Direction from the scene toward the light.
    pub sun_from: [f32; 3],
    pub sun_shadows: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SceneRendering {
    pub scene: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub far_clip: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enclosure_grid: Option<EnclosureGrid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_camera_start: Option<EditorCameraStart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub day_cycle: Option<crate::day_cycle::DayCycle>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview_models: Vec<model::ModelBinding>,
}

impl SceneRendering {
    /// The model binding that draws object `id`, if one does. Validation
    /// keeps an object to one binding.
    pub fn model_binding(&self, id: &str) -> Option<&model::ModelBinding> {
        self.preview_models
            .iter()
            .find(|binding| binding.objects.iter().any(|bound| bound == id))
    }

    /// Check that every object a model binding names is in `scene`, the
    /// scene this entry renders.
    pub fn check_model_objects(&self, scene: &Scene) -> Result<(), String> {
        for (index, binding) in self.preview_models.iter().enumerate() {
            if let Some(missing) = binding.objects.iter().find(|id| scene.object(id).is_none()) {
                return Err(format!(
                    "preview model {index} ({}) binds object {missing}, which {} does not have",
                    binding.asset.display(),
                    self.scene.display()
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EditorCameraStart {
    pub anchor: String,
    pub offset: [f32; 3],
    pub yaw_degrees: f32,
    pub pitch_degrees: f32,
}

impl EditorCameraStart {
    pub fn position(&self, scene: &Scene) -> Option<[f32; 3]> {
        let anchor = scene.object(&self.anchor)?;
        Some(std::array::from_fn(|axis| {
            anchor.center[axis] + self.offset[axis]
        }))
    }

    fn validate(&self) -> Result<(), &'static str> {
        if !identity::valid_label(&self.anchor) {
            return Err("editor camera start requires a valid anchor object ID");
        }
        if !self.offset.into_iter().all(|axis| axis.is_finite())
            || !self.yaw_degrees.is_finite()
            || !(-88. ..=88.).contains(&self.pitch_degrees)
        {
            return Err(
                "editor camera start needs a finite offset and yaw, and pitch from -88 to 88 degrees",
            );
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnclosureGrid {
    pub spacing: f32,
    pub west: String,
    pub east: String,
    pub north: String,
    pub south: String,
    pub floor: String,
    pub ceiling: String,
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_label_prefix: Option<String>,
}

pub struct GridBounds {
    pub left: f32,
    pub right: f32,
    pub front: f32,
    pub back: f32,
    pub floor: f32,
    pub ceiling: f32,
    pub origin: f32,
}

const fn white() -> [u8; 3] {
    [255; 3]
}

fn is_white(color: &[u8; 3]) -> bool {
    *color == white()
}

/// The far clipping plane of a game camera, in metres, in a scene whose
/// rendering settings author no `far_clip`. It is the distance games drew
/// to before the runner applied the scene's own.
pub const DEFAULT_FAR_CLIP: f32 = 1_000.;

/// The far clipping plane game cameras use in `scene`: its authored
/// `rendering.scenes` `far_clip`, or [`DEFAULT_FAR_CLIP`] when the project
/// has no rendering settings or none for that scene.
pub fn game_far_clip(rendering: Option<&ProjectRendering>, scene: &Path) -> f32 {
    rendering
        .and_then(|rendering| rendering.scene(scene))
        .and_then(|scene| scene.far_clip)
        .unwrap_or(DEFAULT_FAR_CLIP)
}

impl ProjectRendering {
    pub fn scene(&self, scene: &Path) -> Option<&SceneRendering> {
        self.scenes.get(self.scene_index(scene)?)
    }

    pub fn scene_index(&self, path: &Path) -> Option<usize> {
        self.scenes
            .iter()
            .position(|appearance| appearance.scene == path)
    }

    pub fn editor_only(&self, id: &str) -> bool {
        self.editor_only_objects.iter().any(|object| object == id)
    }

    pub(crate) fn validate(&self, path: &Path) -> Result<(), ProjectError> {
        let invalid = |reason| ProjectError::Invalid {
            path: path.to_owned(),
            reason,
        };
        let environment = self.environment;
        if ![environment.ambient_brightness, environment.sun_illuminance]
            .into_iter()
            .all(|light| light.is_finite() && light >= 0.)
            || !environment
                .sun_from
                .into_iter()
                .all(|axis| axis.abs() <= 100_000.)
            || environment
                .sun_from
                .into_iter()
                .all(|axis| axis.abs() <= 0.0001)
        {
            return Err(invalid(
                "rendering needs nonnegative finite lighting and a valid sun direction",
            ));
        }
        let mut editor_only = HashSet::new();
        if !self
            .editor_only_objects
            .iter()
            .all(|id| identity::valid_label(id) && editor_only.insert(id))
        {
            return Err(invalid("editor-only object IDs must be valid and unique"));
        }
        let mut scenes = HashSet::new();
        for appearance in &self.scenes {
            validate_relative(&appearance.scene)?;
            if !scenes.insert(&appearance.scene) {
                return Err(invalid("rendering scene paths must be unique"));
            }
            if appearance
                .far_clip
                .is_some_and(|far| !far.is_finite() || far <= 0.1)
            {
                return Err(invalid(
                    "rendering far clip must be finite and greater than 0.1",
                ));
            }
            if let Some(cycle) = &appearance.day_cycle {
                cycle.validate().map_err(invalid)?;
            }
            if let Some(grid) = &appearance.enclosure_grid {
                grid.validate().map_err(invalid)?;
            }
            if let Some(start) = &appearance.editor_camera_start {
                start.validate().map_err(invalid)?;
            }
            let mut modeled = HashSet::new();
            for model in &appearance.preview_models {
                validate_relative(&model.asset)?;
                if model::ModelFormat::of(&model.asset).is_err() {
                    return Err(invalid(
                        "preview model assets must be .glb, .gltf or preview model .json files",
                    ));
                }
                if model.objects.is_empty()
                    || !model
                        .objects
                        .iter()
                        .all(|id| identity::valid_label(id) && modeled.insert(id))
                    || !model
                        .anchor
                        .into_iter()
                        .all(|value| (-0.5..=0.5).contains(&value))
                {
                    return Err(invalid(
                        "preview models need unique object IDs and an anchor within their bounds",
                    ));
                }
            }
        }
        Ok(())
    }
}

impl EnclosureGrid {
    fn validate(&self) -> Result<(), &'static str> {
        let objects = [
            &self.west,
            &self.east,
            &self.north,
            &self.south,
            &self.floor,
            &self.ceiling,
            &self.origin,
        ];
        let distinct: HashSet<_> = objects.into_iter().collect();
        if distinct.len() != objects.len()
            || !objects.into_iter().all(|id| identity::valid_label(id))
        {
            return Err("enclosure grid requires seven distinct object IDs");
        }
        if !self.spacing.is_finite() || self.spacing < 0.1 {
            return Err("enclosure grid spacing must be finite and at least 0.1");
        }
        if self
            .distance_label_prefix
            .as_deref()
            .is_some_and(|prefix| !identity::valid_label(prefix))
        {
            return Err("enclosure grid label prefix must use object ID characters");
        }
        Ok(())
    }

    pub fn bounds(&self, scene: &Scene) -> Result<GridBounds, String> {
        let edge = |id: &str, axis: usize, direction: f32| {
            scene
                .object(id)
                .map(|object| object.center[axis] + direction * object.size[axis] * 0.5)
                .ok_or_else(|| format!("Enclosure grid is missing object {id}"))
        };
        let bounds = GridBounds {
            left: edge(&self.west, 0, 1.)?,
            right: edge(&self.east, 0, -1.)?,
            front: edge(&self.north, 2, 1.)?,
            back: edge(&self.south, 2, -1.)?,
            floor: edge(&self.floor, 1, 1.)?,
            ceiling: edge(&self.ceiling, 1, -1.)?,
            origin: edge(&self.origin, 2, 0.)?,
        };
        let axes = [
            (bounds.left, bounds.right),
            (bounds.front, bounds.back),
            (bounds.floor, bounds.ceiling),
        ];
        if !axes.into_iter().all(|(min, max)| {
            min.abs().max(max.abs()) <= 10_000_000.
                && max - min > 0.07
                && (max - min) / self.spacing <= 4096.
        }) || !(bounds.front..=bounds.back).contains(&bounds.origin)
        {
            return Err("Enclosure grid has invalid bounds or too many lines".into());
        }
        Ok(bounds)
    }
}

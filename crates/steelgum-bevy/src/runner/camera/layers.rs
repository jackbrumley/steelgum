//! Which render layers each camera sees, so a camera can leave out parts
//! of its subject's own body that every other camera and the sun still see.
//!
//! Scenes draw on layer 0. Each hidden region of the profile gets a layer
//! from [`FIRST_LAYER`], marked meshes move onto it, and every camera sees
//! it except a rig that hides the region. Subject meshes, when a rig hides
//! joints, move onto a full-body layer seen by every camera but those rigs,
//! and a trimmed twin per set of hidden joints goes on a layer only the
//! rigs hiding that set see. A camera pulled inside the subject's body
//! sees only the scene's layer. The sun lights the regions and the full body,
//! so the hidden parts still cast their shadows.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::Resource;
use steelgum::camera::{CameraProfile, JointSet, Rig};

/// Far above the layers games and the runner's overlays use (the prompt's
/// 30 and the frame-rate overlay's 31).
pub const FIRST_LAYER: usize = 40;

/// The layers of one profile. See the module documentation.
#[derive(Resource, Clone, Debug, PartialEq)]
pub struct LayerPlan {
    /// Each hidden region and its layer, sorted by name.
    regions: Vec<(String, usize)>,
    /// The full subject body's layer, when any rig hides joints or hides
    /// the subject from a camera pulled inside it.
    full_body: Option<usize>,
    /// Each set of hidden joints and the layer of its trimmed twins.
    joint_sets: Vec<(JointSet, usize)>,
}

impl LayerPlan {
    pub fn new(profile: &CameraProfile) -> Self {
        let regions: Vec<(String, usize)> = profile
            .regions()
            .into_iter()
            .enumerate()
            .map(|(index, region)| (region.to_owned(), FIRST_LAYER + index))
            .collect();
        let sets = profile.joint_sets();
        let full_body = (!sets.is_empty() || profile.hides_subject_inside())
            .then_some(FIRST_LAYER + regions.len());
        let joint_sets = sets
            .into_iter()
            .enumerate()
            .map(|(index, set)| (set, FIRST_LAYER + regions.len() + 1 + index))
            .collect();
        Self {
            regions,
            full_body,
            joint_sets,
        }
    }

    /// The layer a mesh of `region` goes on, or `None` for a region no rig
    /// hides, which stays on the scene's layer.
    pub fn region(&self, region: &str) -> Option<usize> {
        self.regions
            .iter()
            .find(|(name, _)| name == region)
            .map(|(_, layer)| *layer)
    }

    /// The layer the full subject body goes on, when any rig hides joints.
    pub fn full_body(&self) -> Option<usize> {
        self.full_body
    }

    /// Each set of hidden joints with the layer of its trimmed twins.
    pub fn joint_sets(&self) -> &[(JointSet, usize)] {
        &self.joint_sets
    }

    /// What a camera on `rig` sees: the scene, every region it does not
    /// hide, and the full body or the twin trimmed of its hidden joints.
    pub fn camera(&self, rig: &Rig) -> RenderLayers {
        let mut layers = RenderLayers::layer(0);
        for (region, layer) in &self.regions {
            if !rig.hidden_regions().contains(region) {
                layers = layers.with(*layer);
            }
        }
        let trimmed = JointSet::of(rig).and_then(|set| {
            self.joint_sets
                .iter()
                .find(|(known, _)| *known == set)
                .map(|(_, layer)| *layer)
        });
        match (trimmed, self.full_body) {
            (Some(layer), _) | (None, Some(layer)) => layers.with(layer),
            (None, None) => layers,
        }
    }

    /// What a camera pulled inside its subject's body sees: the scene
    /// alone, without the subject's meshes or any hidden region.
    pub fn inside(&self) -> RenderLayers {
        RenderLayers::layer(0)
    }

    /// What a camera that hides nothing sees, such as a lens.
    pub fn unhidden(&self) -> RenderLayers {
        let layers = self
            .regions
            .iter()
            .fold(RenderLayers::layer(0), |layers, (_, layer)| {
                layers.with(*layer)
            });
        match self.full_body {
            Some(layer) => layers.with(layer),
            None => layers,
        }
    }

    /// The layers the sun lights besides the game's: every region and the
    /// full body, never a trimmed twin.
    pub fn lit(&self) -> Vec<usize> {
        self.regions
            .iter()
            .map(|(_, layer)| *layer)
            .chain(self.full_body)
            .collect()
    }
}

//! Portable scene snapshots for exporting the viewport to other tools.
use std::{fs, path::Path};

use anyhow::{Context as _, Result};
use serde::Serialize;
use steelgum::{SceneObject, rendering::RenderEnvironment};

mod glb;

#[derive(Serialize)]
pub(crate) struct Snapshot {
    pub objects: Vec<SceneObject>,
    pub position: [f32; 3],
    pub orientation: [f32; 4],
    pub pivot: [f32; 3],
    pub vertical_fov: f32,
    pub orthographic_height: Option<f32>,
    pub near: f32,
    pub far: f32,
    pub lighting: RenderEnvironment,
    pub flat: bool,
}

#[cfg(any(target_os = "linux", windows))]
pub(super) fn snapshot(view: &super::View, orbit: super::camera::Orbit) -> Snapshot {
    use super::{camera::Lens, frame::FrameInput};

    let frame = FrameInput::new(view, orbit, [1280, 720]);
    let (vertical_fov, orthographic_height) = match frame.camera.lens {
        Lens::Perspective { vertical_fov } => (vertical_fov, None),
        Lens::Orthographic { height } => (0., Some(height)),
    };
    Snapshot {
        objects: frame.visible_objects().cloned().collect(),
        position: frame.camera.position.to_array(),
        orientation: frame.camera.orientation.to_array(),
        pivot: orbit.target(view).to_array(),
        vertical_fov,
        orthographic_height,
        near: frame.camera.near,
        far: frame.camera.far,
        lighting: frame.environment,
        flat: frame.flat_lighting(),
    }
}

impl Snapshot {
    pub fn export_o3de(&self, path: &Path) -> Result<()> {
        fs::write(path, glb::encode(self)?)
            .with_context(|| format!("Could not write {}", path.display()))
    }
}

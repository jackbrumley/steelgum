//! Portable scene snapshots for external preview applications.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context as _, Result, anyhow};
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
    snapshot_at(view, orbit, [1280, 720])
}

#[cfg(any(target_os = "linux", windows))]
pub(super) fn snapshot_at(
    view: &super::View,
    orbit: super::camera::Orbit,
    size: [u32; 2],
) -> Snapshot {
    use super::{camera::Lens, frame::FrameInput};

    let frame = FrameInput::new(view, orbit, size);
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

pub(crate) fn open_godot(snapshot: Snapshot) -> Result<()> {
    let executable = godot_executable()?;
    let workspace = tempfile::Builder::new()
        .prefix("steelgum-godot-")
        .tempdir()?;
    fs::write(workspace.path().join("project.godot"), GODOT_PROJECT)?;
    fs::write(
        workspace.path().join("preview.gd"),
        include_str!("external/preview.gd"),
    )?;
    fs::write(
        workspace.path().join("scene.json"),
        serde_json::to_vec(&snapshot)?,
    )?;
    let child = Command::new(&executable)
        .args(["--path"])
        .arg(workspace.path())
        .args(["--script", "res://preview.gd"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .with_context(|| format!("Could not start {}", executable.display()))?;
    // Keep the temporary project alive until its window closes.
    let mut child = child;
    let status = child.wait().context("Waiting for the Godot preview")?;
    anyhow::ensure!(status.success(), "Godot preview exited with {status}");
    Ok(())
}

fn godot_executable() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("STEELGUM_GODOT") {
        return Ok(PathBuf::from(path));
    }
    let names = if cfg!(windows) {
        ["godot4.exe", "godot.exe"]
    } else {
        ["godot4", "godot"]
    };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .flat_map(|folder| names.map(|name| folder.join(name)))
        .find(|path| path.is_file())
        .ok_or_else(|| anyhow!("Install Godot 4 on PATH or set STEELGUM_GODOT to its executable."))
}

const GODOT_PROJECT: &str = r#"
config_version=5

[application]
config/name="Steelgum · Godot Preview"

[display]
window/size/viewport_width=1280
window/size/viewport_height=720

[rendering]
renderer/rendering_method="gl_compatibility"
"#;

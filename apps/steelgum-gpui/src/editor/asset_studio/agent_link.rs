//! Opening what an agent rendered in the Asset Studio, at the agent's
//! camera, so the person can look around what the agent saw.

use anyhow::{Context as _, Result, ensure};
use gpui::Context;
use steelgum::look::{AssetLook, LookLayer};

use super::{Display, Placement};
use crate::agent_activity::{Entry, StudioSubject};
use crate::editor::ReviewWindow;
use crate::studio::live::ClipChoice;
use crate::studio::live::orbit::OrbitCamera;

/// What the Asset Studio shows to reproduce an agent's render.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::editor) struct Reconstruction {
    pub(in crate::editor) look: AssetLook,
    pub(in crate::editor) clip: Option<ClipChoice>,
    pub(in crate::editor) time: f32,
    pub(in crate::editor) display: Display,
    /// The image's camera; a strip's grid image has none.
    pub(in crate::editor) camera: Option<OrbitCamera>,
}

/// The look, clip, time and camera behind one image of a logged call.
pub(in crate::editor) fn reconstruct(entry: &Entry, image: usize) -> Result<Reconstruction> {
    let subject = entry.studio.as_ref().with_context(|| {
        format!(
            "Call {} recorded no models to open in the Asset Studio; only renders and animation strips of glTF models do.",
            entry.seq
        )
    })?;
    let camera = match entry.images.get(image) {
        Some(shown) => shown
            .camera
            .as_ref()
            .map(OrbitCamera::from_agent)
            .transpose()?,
        None => None,
    };
    Ok(Reconstruction {
        look: look_of(subject)?,
        clip: clip_of(subject),
        time: subject.time,
        // On the spot the turntable view keeps the body still until played.
        display: if subject.in_place {
            Display::Turntable
        } else {
            Display::Free
        },
        camera,
    })
}

fn look_of(subject: &StudioSubject) -> Result<AssetLook> {
    let (base, layers) = subject
        .assets
        .split_first()
        .context("The call recorded an empty list of models")?;
    let name = base.path.file_stem().map_or_else(
        || base.path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    Ok(AssetLook {
        hide_joints: base.hide_joints.clone(),
        layers: layers
            .iter()
            .map(|layer| LookLayer {
                path: layer.path.clone(),
                hide_joints: layer.hide_joints.clone(),
            })
            .collect(),
        ..AssetLook::of(name, base.path.clone())
    })
}

/// The recorded clip. An animation without an asset plays from the
/// skeleton's model, which for these calls is the first asset.
fn clip_of(subject: &StudioSubject) -> Option<ClipChoice> {
    let clip = subject.clip.as_ref()?;
    match (&clip.file, &clip.animation) {
        (Some(file), _) => Some(ClipChoice::File(file.clone())),
        (None, Some(name)) => Some(ClipChoice::Animation {
            asset: clip
                .asset
                .clone()
                .or_else(|| subject.assets.first().map(|asset| asset.path.clone()))?,
            name: name.clone(),
        }),
        (None, None) => None,
    }
}

impl ReviewWindow {
    /// Open one image of a logged render or strip in the Asset Studio.
    pub(in crate::editor) fn open_agent_entry_in_studio(
        &mut self,
        seq: u64,
        image: usize,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let entry = self
            .agent_log_entry(seq)
            .with_context(|| format!("Call {seq} is not in the agent activity log."))?;
        ensure!(
            image == 0 || image < entry.images.len(),
            "Call {seq} has no image {image}."
        );
        let shown = reconstruct(&entry, image)?;
        self.open_asset_studio(cx);
        let studio = &mut self.studio;
        studio.look = Some(shown.look);
        studio.look_file = None;
        studio.clip = shown.clip;
        studio.time = shown.time;
        studio.display = shown.display;
        studio.joint = None;
        self.reload_studio_subject(shown.camera.map_or(Placement::Frame, Placement::Exact), cx);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::*;

    fn entry(studio: serde_json::Value, camera: serde_json::Value) -> Entry {
        serde_json::from_value(json!({
            "seq": 7,
            "at": "2026-12-04T10:00:00+10:00",
            "session": {"server_pid": 1, "server_started": "2026-12-04T09:00:00.000+10:00"},
            "tool": "steelgum_render",
            "summary": "Rendered 1 isolated view(s)",
            "images": [{"name": "front", "file": "7-0.png", "bytes": 10, "camera": camera}],
            "studio": studio,
        }))
        .unwrap()
    }

    #[test]
    fn rebuilds_the_look_clip_time_and_camera_an_agent_rendered() {
        let camera = json!({"eye": [0, 1, -4], "target": [0, 1, 0], "up": [0, 1, 0],
                            "vertical_fov_degrees": 30});
        let logged = entry(
            json!({"assets": [{"path": "a/body.glb", "hide_joints": ["spine"]}, {"path": "a/coat.glb"}],
                   "clip": {"animation": "Walk"}, "time": 0.5, "in_place": true}),
            camera,
        );
        let shown = reconstruct(&logged, 0).unwrap();
        assert_eq!(shown.look.base, PathBuf::from("a/body.glb"));
        assert_eq!(shown.look.hide_joints, ["spine"]);
        assert_eq!(shown.look.layers[0].path, PathBuf::from("a/coat.glb"));
        assert_eq!(
            shown.clip,
            Some(ClipChoice::Animation {
                asset: "a/body.glb".into(),
                name: "Walk".into()
            })
        );
        assert_eq!((shown.time, shown.display), (0.5, Display::Turntable));
        let camera = shown.camera.unwrap();
        assert!(camera.yaw_degrees.abs() < 1e-3 && camera.pitch_degrees.abs() < 1e-3);
        assert!((camera.distance - 4.).abs() < 1e-4);
    }

    #[test]
    fn a_call_without_models_or_camera_says_so() {
        let strip = entry(
            json!({"assets": [{"path": "a/body.glb"}], "clip": {"file": "c/walk.clip.json"}}),
            json!(null),
        );
        let shown = reconstruct(&strip, 0).unwrap();
        assert!(shown.camera.is_none());
        assert_eq!(shown.display, Display::Free);
        assert_eq!(
            shown.clip,
            Some(ClipChoice::File("c/walk.clip.json".into()))
        );
        let mut scene = strip.clone();
        scene.studio = None;
        let error = reconstruct(&scene, 0).unwrap_err().to_string();
        assert!(error.contains("recorded no models"), "{error}");
    }
}

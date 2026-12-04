//! The Animation panel: play any clip on any skinned asset, for any game.
//!
//! The panel renders the clip through the same operation as
//! `steelgum_animation_strip` (frames mode, one view) and plays the frames
//! back as an image sequence with play, pause, scrub, speed, frame steps and
//! loop. Turntable orbits the camera as the clip plays, treadmill plays the
//! clip on the spot over a scrolling ground, and free lets a person or agent
//! choose the orbit. Changing the asset, clip, display or overlays renders
//! again. Every control is an editor command, so agents drive it through
//! `steelgum_run_command` and see it with `steelgum_capture` target `animation`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result, ensure};
use gpui::{Image, Task};
use steelgum_model::motion::ContactReport;
use serde_json::{Value, json};

mod actions;
mod catalog;
mod view;

pub(in crate::editor) use catalog::Catalog;

pub(in crate::editor) const SPEEDS: [f32; 5] = [0.1, 0.25, 0.5, 1., 2.];
pub(in crate::editor) const SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.1..=2.;
/// Frames rendered per second of clip.
const FPS: f32 = 24.;
const MAX_FRAMES: usize = 600;
const FRAME_SIZE: [u32; 2] = [640, 480];
/// Degrees the turntable camera turns per second of clip.
const TURNTABLE: f32 = 30.;
const PLAYBACK_TICK: Duration = Duration::from_millis(33);
const DEFAULT_PITCH: f32 = 12.;
const DEFAULT_YAW: f32 = 35.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum Display {
    /// The camera circles the body as the clip plays.
    Turntable,
    /// The body plays on the spot; the ground scrolls by its travel.
    Treadmill,
    /// The body travels; the camera stays at the chosen orbit.
    Free,
}

impl Display {
    pub(in crate::editor) const ALL: [Self; 3] = [Self::Turntable, Self::Treadmill, Self::Free];

    pub(in crate::editor) fn name(self) -> &'static str {
        match self {
            Self::Turntable => "turntable",
            Self::Treadmill => "treadmill",
            Self::Free => "free",
        }
    }

    pub(in crate::editor) fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|display| display.name() == name)
            .with_context(|| format!("Unknown display {name}. Use turntable, treadmill or free."))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum Overlay {
    Ground,
    Skeleton,
    Trails,
    Contacts,
}

impl Overlay {
    pub(in crate::editor) const ALL: [Self; 4] =
        [Self::Ground, Self::Skeleton, Self::Trails, Self::Contacts];

    pub(in crate::editor) fn name(self) -> &'static str {
        match self {
            Self::Ground => "ground",
            Self::Skeleton => "skeleton",
            Self::Trails => "trails",
            Self::Contacts => "contacts",
        }
    }

    pub(in crate::editor) fn parse(name: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|overlay| overlay.name() == name)
            .with_context(|| {
                format!("Unknown overlay {name}. Use ground, skeleton, trails or contacts.")
            })
    }
}

/// A clip file, or an animation stored in a GLB, written `MODEL.glb#NAME`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::editor) enum ClipChoice {
    File(PathBuf),
    Animation { asset: PathBuf, name: String },
}

impl ClipChoice {
    pub(in crate::editor) fn parse(text: &str) -> Result<Self> {
        if let Some((asset, name)) = text.rsplit_once('#') {
            ensure!(
                !name.is_empty() && (asset.ends_with(".glb") || asset.ends_with(".gltf")),
                "Name a GLB animation as MODEL.glb#NAME"
            );
            return Ok(Self::Animation {
                asset: asset.into(),
                name: name.to_owned(),
            });
        }
        ensure!(
            text.ends_with(steelgum::animation::CLIP_EXTENSION),
            "Name a clip as PATH.clip.json or MODEL.glb#NAME"
        );
        Ok(Self::File(text.into()))
    }

    pub(in crate::editor) fn label(&self) -> String {
        match self {
            Self::File(path) => path.display().to_string(),
            Self::Animation { asset, name } => format!("{}#{name}", asset.display()),
        }
    }

    fn request(&self) -> Value {
        match self {
            Self::File(path) => json!({"file": path}),
            Self::Animation { asset, name } => json!({"animation": name, "asset": asset}),
        }
    }
}

/// Frames rendered for the current settings.
pub(in crate::editor) struct Rendered {
    pub(in crate::editor) times: Vec<f32>,
    pub(in crate::editor) images: Vec<Arc<Image>>,
    /// Each contact joint's measurements from the strip report.
    pub(in crate::editor) contacts: Vec<ContactReport>,
}

pub(in crate::editor) struct AnimationViewer {
    pub(in crate::editor) catalog: Option<Result<Catalog, String>>,
    scanning: bool,
    pub(in crate::editor) asset: Option<PathBuf>,
    pub(in crate::editor) extras: Vec<PathBuf>,
    pub(in crate::editor) clip: Option<ClipChoice>,
    pub(in crate::editor) display: Display,
    pub(in crate::editor) overlays: Vec<Overlay>,
    pub(in crate::editor) contact_joints: Vec<String>,
    pub(in crate::editor) trail_joints: Vec<String>,
    pub(in crate::editor) yaw: f32,
    pub(in crate::editor) pitch: f32,
    pub(in crate::editor) playing: bool,
    pub(in crate::editor) looping: bool,
    pub(in crate::editor) speed: f32,
    pub(in crate::editor) time: f32,
    pub(in crate::editor) rendered: Option<Rendered>,
    pub(in crate::editor) rendering: bool,
    pub(in crate::editor) error: Option<String>,
    generation: u64,
    ticker: Option<Task<()>>,
    pub(in crate::editor) scrub: view::ScrubBounds,
}

impl Default for AnimationViewer {
    fn default() -> Self {
        Self {
            catalog: None,
            scanning: false,
            asset: None,
            extras: Vec::new(),
            clip: None,
            display: Display::Turntable,
            overlays: vec![Overlay::Ground],
            contact_joints: Vec::new(),
            trail_joints: Vec::new(),
            yaw: DEFAULT_YAW,
            pitch: DEFAULT_PITCH,
            playing: false,
            looping: true,
            speed: 1.,
            time: 0.,
            rendered: None,
            rendering: false,
            error: None,
            generation: 0,
            ticker: None,
            scrub: Default::default(),
        }
    }
}

impl AnimationViewer {
    pub(in crate::editor) fn duration(&self) -> f32 {
        self.rendered
            .as_ref()
            .and_then(|rendered| rendered.times.last().copied())
            .unwrap_or(0.)
    }

    /// The rendered frame nearest the playhead.
    pub(in crate::editor) fn frame(&self) -> Option<usize> {
        let rendered = self.rendered.as_ref()?;
        nearest(&rendered.times, self.time)
    }

    pub(in crate::editor) fn shows(&self, overlay: Overlay) -> bool {
        self.overlays.contains(&overlay)
    }

    /// Move the playhead by `seconds` of clip time, wrapping or stopping at the end.
    fn advance(&mut self, seconds: f32) {
        let duration = self.duration();
        if duration <= 0. {
            self.time = 0.;
            self.playing = false;
            return;
        }
        let next = self.time + seconds;
        if next <= duration {
            self.time = next;
        } else if self.looping {
            self.time = next.rem_euclid(duration);
        } else {
            self.time = duration;
            self.playing = false;
        }
    }

    /// The `steelgum_animation_strip` request for the current settings.
    pub(in crate::editor) fn request(&self, duration: f32) -> Result<Value> {
        let asset = self
            .asset
            .as_ref()
            .context("Choose a skinned asset first.")?;
        let clip = self.clip.as_ref().context("Choose a clip first.")?;
        let assets: Vec<Value> = std::iter::once(asset)
            .chain(&self.extras)
            .map(|path| json!({"path": path}))
            .collect();
        let count = ((duration * FPS).ceil() as usize + 1).clamp(1, MAX_FRAMES);
        let (travel, yaw, turntable) = match self.display {
            Display::Turntable => ("in_place", self.yaw, Some(TURNTABLE)),
            Display::Treadmill => ("treadmill", self.yaw, None),
            Display::Free => ("root_motion", self.yaw, None),
        };
        let mut overlays = json!({
            "ground": self.shows(Overlay::Ground),
            "skeleton": self.shows(Overlay::Skeleton),
        });
        if self.shows(Overlay::Trails) && !self.trail_joints.is_empty() {
            overlays["trails"] = json!(self.trail_joints);
        }
        if self.shows(Overlay::Contacts) && !self.contact_joints.is_empty() {
            overlays["contacts"] = json!({"joints": self.contact_joints});
        }
        let mut request = json!({
            "assets": assets,
            "clip": clip.request(),
            "times": {"count": count},
            "views": [{"name": "viewer", "orbit": {"yaw_degrees": yaw, "pitch_degrees": self.pitch}}],
            "travel": travel,
            "mode": "frames",
            "overlays": overlays,
            "size": FRAME_SIZE,
        });
        if let Some(rate) = turntable {
            request["turntable_degrees_per_second"] = json!(rate);
        }
        Ok(request)
    }

    /// What an agent sees after a command.
    pub(in crate::editor) fn agent_state(&self) -> Value {
        json!({
            "asset": self.asset,
            "extra_assets": self.extras,
            "clip": self.clip.as_ref().map(ClipChoice::label),
            "display": self.display.name(),
            "overlays": self.overlays.iter().map(|overlay| overlay.name()).collect::<Vec<_>>(),
            "contact_joints": self.contact_joints,
            "trail_joints": self.trail_joints,
            "orbit": {"yaw_degrees": self.yaw, "pitch_degrees": self.pitch},
            "playing": self.playing,
            "looping": self.looping,
            "speed": self.speed,
            "time": self.time,
            "duration": self.duration(),
            "frame": self.frame(),
            "frames": self.rendered.as_ref().map(|rendered| rendered.times.len()),
            "rendering": self.rendering,
            "error": self.error,
            "contacts": self.rendered.as_ref().map(|rendered| &rendered.contacts),
        })
    }
}

/// The index of the time nearest `time`.
fn nearest(times: &[f32], time: f32) -> Option<usize> {
    times
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (*a - time).abs().total_cmp(&(*b - time).abs()))
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clip_choices_displays_and_overlays() {
        assert_eq!(
            ClipChoice::parse("models/hero.glb#Walk").unwrap(),
            ClipChoice::Animation {
                asset: "models/hero.glb".into(),
                name: "Walk".into()
            }
        );
        assert_eq!(
            ClipChoice::parse("clips/walk.clip.json").unwrap(),
            ClipChoice::File("clips/walk.clip.json".into())
        );
        assert!(ClipChoice::parse("walk.json").is_err());
        assert!(ClipChoice::parse("hero.glb#").is_err());
        assert_eq!(Display::parse("treadmill").unwrap(), Display::Treadmill);
        assert!(Display::parse("orbit").is_err());
        assert_eq!(Overlay::parse("contacts").unwrap(), Overlay::Contacts);
    }

    #[test]
    fn playback_wraps_when_looping_and_stops_otherwise() {
        let mut viewer = AnimationViewer {
            rendered: Some(Rendered {
                times: vec![0., 0.5, 1.],
                images: Vec::new(),
                contacts: Vec::new(),
            }),
            playing: true,
            ..Default::default()
        };
        viewer.advance(1.25);
        assert!((viewer.time - 0.25).abs() < 1e-5 && viewer.playing);
        // Halfway between two frames shows the earlier one.
        assert_eq!(viewer.frame(), Some(0));
        viewer.looping = false;
        viewer.advance(2.);
        assert_eq!(viewer.time, 1.);
        assert!(!viewer.playing);
        assert_eq!(viewer.frame(), Some(2));
    }

    #[test]
    fn builds_the_strip_request_for_each_display() {
        let mut viewer = AnimationViewer {
            asset: Some("hero.glb".into()),
            extras: vec!["coat.glb".into()],
            clip: Some(ClipChoice::Animation {
                asset: "hero.glb".into(),
                name: "Walk".into(),
            }),
            contact_joints: vec!["foot_l".into()],
            overlays: vec![Overlay::Ground, Overlay::Contacts],
            ..Default::default()
        };
        let turntable = viewer.request(1.).unwrap();
        assert_eq!(turntable["travel"], "in_place");
        assert_eq!(turntable["turntable_degrees_per_second"], TURNTABLE);
        assert_eq!(turntable["times"]["count"], 25);
        assert_eq!(turntable["assets"][1]["path"], "coat.glb");
        assert_eq!(turntable["overlays"]["contacts"]["joints"][0], "foot_l");
        assert!(turntable["overlays"].get("trails").is_none());
        viewer.display = Display::Treadmill;
        assert_eq!(viewer.request(1.).unwrap()["travel"], "treadmill");
        viewer.display = Display::Free;
        let free = viewer.request(100.).unwrap();
        assert_eq!(free["travel"], "root_motion");
        assert_eq!(free["times"]["count"], MAX_FRAMES);
        assert!(free.get("turntable_degrees_per_second").is_none());
        viewer.asset = None;
        assert!(viewer.request(1.).is_err());
    }
}

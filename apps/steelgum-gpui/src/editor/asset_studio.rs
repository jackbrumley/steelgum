//! The Asset Studio: browse every model in the project, see one on its own
//! in a live 3D view, dress a skinned base with layers and attachments on
//! joints, play clips on it, inspect it and check clearance.
//!
//! It is the one owner of the editor's asset viewing: the live view is a
//! second painter on the viewport's renderer (see `crate::viewport`), and
//! posing goes through `crate::studio::live`, the same code as the
//! `steelgum_render` and `steelgum_animation_strip` tools. Every control is
//! an editor command (`panel.asset_studio` and `studio.*`), so agents drive
//! the panel through `steelgum_run_command` and see it with
//! `steelgum_capture` target `asset_studio`. A look the person builds is
//! saved as a `steelgum.asset-look` document.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context as _, Result};
use gpui::Task;
use serde_json::{Value, json};
use steelgum::look::AssetLook;

use crate::studio::animation::request::Travel;
use crate::studio::live::{ClipChoice, Followed, LiveSubject, Staging};
use crate::viewport::StudioViewport;

mod actions;
pub(in crate::editor) mod agent_link;
mod catalog;
pub(in crate::editor) mod dress;
mod model_names;
mod playback;
mod sidebar;
mod thumbnails;
mod view;

pub(in crate::editor) use catalog::{Catalog, ModelFilter};
pub(in crate::editor) use thumbnails::Thumbnails;

pub(in crate::editor) const SPEEDS: [f32; 5] = [0.1, 0.25, 0.5, 1., 2.];
pub(in crate::editor) const SPEED_RANGE: std::ops::RangeInclusive<f32> = 0.1..=2.;
/// Frames per second a frame step moves by.
pub(in crate::editor) const STEP_FPS: f32 = 24.;
/// Degrees the turntable camera turns per second of clip.
const TURNTABLE: f32 = 30.;
const PLAYBACK_TICK: Duration = Duration::from_millis(33);
/// Metres within which clearance colours a layer's vertices.
pub(in crate::editor) const DEFAULT_GAP: f32 = 0.005;
pub(in crate::editor) const GAP_RANGE: std::ops::RangeInclusive<f32> = 0.0..=0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum Display {
    /// The camera circles the subject as the clip plays.
    Turntable,
    /// The subject plays on the spot; the ground scrolls by its travel.
    Treadmill,
    /// The subject travels; the camera stays where the person put it.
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

    fn travel(self) -> Travel {
        match self {
            Self::Turntable => Travel::InPlace,
            Self::Treadmill => Travel::Treadmill,
            Self::Free => Travel::RootMotion,
        }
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

/// Listing the project's models.
pub(in crate::editor) enum Listing {
    NotListed,
    Scanning {
        /// A model chosen before the list was ready, shown once it is.
        then_show: Option<PathBuf>,
    },
    Listed(Result<Catalog, String>),
}

/// The live subject for the current look, clip and followed joints.
pub(in crate::editor) enum Subject {
    /// No asset is chosen.
    Empty,
    /// Loading in the background; a newer load replaces an older one.
    Loading {
        generation: u64,
    },
    Ready(Arc<LiveSubject>),
    Failed(String),
}

/// Whether a clip is playing.
pub(in crate::editor) enum Playback {
    Paused,
    /// The ticker task advances the playhead until it is dropped.
    Playing {
        _ticker: Task<()>,
    },
}

/// What inspection reported about the base asset.
pub(in crate::editor) enum Inspection {
    None,
    Loading(PathBuf),
    Ready(Arc<Value>),
    Failed(String),
}

pub(in crate::editor) struct AssetStudio {
    /// The project folder the rest of this state belongs to.
    project: Option<PathBuf>,
    pub(in crate::editor) listing: Listing,
    pub(in crate::editor) filter: ModelFilter,
    /// The base, its layers and attachments: the look being viewed.
    pub(in crate::editor) look: Option<AssetLook>,
    /// The look file this look was opened from or saved to.
    pub(in crate::editor) look_file: Option<PathBuf>,
    pub(in crate::editor) clip: Option<ClipChoice>,
    pub(in crate::editor) display: Display,
    pub(in crate::editor) overlays: Vec<Overlay>,
    pub(in crate::editor) contact_joints: Vec<String>,
    pub(in crate::editor) trail_joints: Vec<String>,
    pub(in crate::editor) playback: Playback,
    pub(in crate::editor) looping: bool,
    pub(in crate::editor) speed: f32,
    pub(in crate::editor) time: f32,
    pub(in crate::editor) subject: Subject,
    generation: u64,
    /// The joint marked in the view, by name.
    pub(in crate::editor) joint: Option<String>,
    /// The clearance gap in metres, while clearance colouring is on.
    pub(in crate::editor) clearance: Option<f32>,
    pub(in crate::editor) inspection: Inspection,
    pub(in crate::editor) thumbnails: Thumbnails,
    /// Where the camera goes when the subject being loaded is ready.
    placement: Placement,
    pub(in crate::editor) viewport: StudioViewport,
}

/// Where the live camera goes when a subject finishes loading.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::editor) enum Placement {
    /// Keep the current camera, as when a layer or clip changes.
    Keep,
    /// Fit the new subject, as when another asset is chosen.
    Frame,
    /// Show it from exactly this camera, such as one an agent rendered from.
    Exact(crate::studio::live::orbit::OrbitCamera),
}

impl Default for AssetStudio {
    fn default() -> Self {
        Self {
            project: None,
            listing: Listing::NotListed,
            filter: ModelFilter::All,
            look: None,
            look_file: None,
            clip: None,
            display: Display::Turntable,
            overlays: vec![Overlay::Ground],
            contact_joints: Vec::new(),
            trail_joints: Vec::new(),
            playback: Playback::Paused,
            looping: true,
            speed: 1.,
            time: 0.,
            subject: Subject::Empty,
            generation: 0,
            joint: None,
            clearance: None,
            inspection: Inspection::None,
            thumbnails: Thumbnails::default(),
            placement: Placement::Frame,
            viewport: StudioViewport::default(),
        }
    }
}

impl AssetStudio {
    pub(in crate::editor) fn catalog(&self) -> Option<&Catalog> {
        match &self.listing {
            Listing::Listed(Ok(catalog)) => Some(catalog),
            _ => None,
        }
    }

    pub(in crate::editor) fn ready(&self) -> Option<&Arc<LiveSubject>> {
        match &self.subject {
            Subject::Ready(subject) => Some(subject),
            _ => None,
        }
    }

    pub(in crate::editor) fn playing(&self) -> bool {
        matches!(self.playback, Playback::Playing { .. })
    }

    pub(in crate::editor) fn shows(&self, overlay: Overlay) -> bool {
        self.overlays.contains(&overlay)
    }

    /// The loaded clip's length in seconds, or 0 without one.
    pub(in crate::editor) fn duration(&self) -> f32 {
        self.ready()
            .and_then(|subject| subject.clip.as_ref())
            .map_or(0., |clip| clip.duration)
    }

    /// The joints trail and contact overlays follow while they are shown.
    fn followed(&self) -> Followed {
        Followed {
            trails: if self.shows(Overlay::Trails) {
                self.trail_joints.clone()
            } else {
                Vec::new()
            },
            contacts: if self.shows(Overlay::Contacts) {
                self.contact_joints.clone()
            } else {
                Vec::new()
            },
        }
    }

    /// The live view's input for the loaded subject.
    pub(in crate::editor) fn studio_view(
        &self,
        quality: crate::settings::ViewportQuality,
    ) -> Option<crate::viewport::StudioView> {
        let subject = Arc::clone(self.ready()?);
        let joint = self
            .joint
            .as_deref()
            .and_then(|name| subject.joint(name).ok());
        Some(crate::viewport::StudioView {
            staging: Staging {
                time: self.time,
                travel: self.display.travel(),
                ground: self.shows(Overlay::Ground),
                skeleton: self.shows(Overlay::Skeleton),
                joint,
                clearance: self.clearance,
            },
            subject,
            quality,
        })
    }

    /// Whether the live view shows the current subject and camera. With no
    /// subject there is nothing to wait for.
    pub(in crate::editor) fn settled(&self, quality: crate::settings::ViewportQuality) -> bool {
        self.studio_view(quality)
            .is_none_or(|view| self.viewport.settled(&view))
    }

    /// The clips the base can play and the layers it can wear, as the tool
    /// menu lists them, or `None` before the models are listed or a skinned
    /// base is chosen.
    fn choices(&self) -> Option<Choices> {
        let catalog = self.catalog()?;
        let look = self.look.as_ref()?;
        let base = catalog.model(&look.base)?;
        base.skinned.then(|| Choices {
            clips: catalog
                .clips_for(&base.path)
                .iter()
                .map(ClipChoice::label)
                .collect(),
            wearables: catalog
                .wearables_for(base)
                .map(|layer| Wearable {
                    asset: layer.path.clone(),
                    worn: look.layers.iter().any(|worn| worn.path == layer.path),
                })
                .collect(),
        })
    }

    /// What an agent sees after a command.
    pub(in crate::editor) fn agent_state(
        &self,
        quality: crate::settings::ViewportQuality,
    ) -> Value {
        let camera = self
            .viewport
            .camera()
            .map(|camera| crate::agent_activity::Camera::from(camera.pose()));
        let choices = self.choices();
        json!({
            "models": self.catalog().map(|catalog| catalog.models.len()),
            "listing": matches!(self.listing, Listing::Scanning { .. }),
            "show_when_listed": match &self.listing {
                Listing::Scanning { then_show } => then_show.as_deref(),
                Listing::NotListed | Listing::Listed(_) => None,
            },
            "filter": self.filter.name(),
            "look": self.look,
            "look_file": self.look_file,
            "clip": self.clip.as_ref().map(ClipChoice::label),
            "clips": choices.as_ref().map(|choices| &choices.clips),
            "wearables": choices.as_ref().map(|choices| &choices.wearables),
            "subject": match &self.subject {
                Subject::Empty => json!("empty"),
                Subject::Loading { .. } => json!("loading"),
                Subject::Ready(subject) => json!({
                    "joints": subject.joints.len(),
                    "clip": subject.clip.as_ref().map(|clip| json!({
                        "name": clip.name, "from": clip.from, "duration": clip.duration,
                    })),
                    "bounds": subject.bounds(self.display.travel()),
                }),
                Subject::Failed(error) => json!({"error": error}),
            },
            "display": self.display.name(),
            "overlays": self.overlays.iter().map(|overlay| overlay.name()).collect::<Vec<_>>(),
            "contact_joints": self.contact_joints,
            "trail_joints": self.trail_joints,
            "playing": self.playing(),
            "looping": self.looping,
            "speed": self.speed,
            "time": self.time,
            "duration": self.duration(),
            "joint": self.joint,
            "clearance_gap": self.clearance,
            "camera": camera,
            "camera_moving": !self.settled(quality),
            "rendered_frames": self.viewport.rendered_frames(),
            "thumbnails": self.thumbnails.summary(),
        })
    }
}

/// What the tool menu offers a skinned base, for agents.
struct Choices {
    /// Clip labels, as `studio.select_clip` takes them.
    clips: Vec<String>,
    wearables: Vec<Wearable>,
}

#[derive(serde::Serialize)]
struct Wearable {
    asset: PathBuf,
    worn: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_displays_and_overlays() {
        assert_eq!(Display::parse("treadmill").unwrap(), Display::Treadmill);
        assert!(Display::parse("orbit").is_err());
        assert_eq!(Display::Free.travel(), Travel::RootMotion);
        assert_eq!(Overlay::parse("contacts").unwrap(), Overlay::Contacts);
        assert!(Overlay::parse("bones").is_err());
    }

    #[test]
    fn follows_trail_and_contact_joints_only_while_shown() {
        let mut studio = AssetStudio {
            contact_joints: vec!["foot_l".into()],
            trail_joints: vec!["hand_r".into()],
            ..AssetStudio::default()
        };
        assert_eq!(studio.followed(), Followed::default());
        studio.overlays.push(Overlay::Contacts);
        assert_eq!(studio.followed().contacts, ["foot_l"]);
        assert!(studio.followed().trails.is_empty());
    }
}

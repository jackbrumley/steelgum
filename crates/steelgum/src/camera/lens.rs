//! Render-to-texture lenses: a second camera drawn into an image that a
//! surface shows, such as a magnified optic, a mirror or a screen showing a
//! security camera.

use glam::{Quat, Vec3};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::rig::FovMode;

/// One lens.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lens {
    /// A stable ID, unique in the profile.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// Where the lens looks from.
    pub view: LensView,
    /// The field of view before magnification, in degrees.
    #[schemars(range(min = 1, max = 170))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub fov_degrees: f32,
    /// How many times the lens enlarges: 1 for a mirror or a screen, 4 for
    /// a 4× optic. It narrows the field of view to match.
    #[schemars(range(min = 1, max = 100))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub magnification: f32,
    /// The near clipping plane, in metres.
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub near_clip: f32,
    /// The image the lens draws into, as width and height in pixels.
    pub target_size: [u32; 2],
    /// Which surface shows the image.
    pub display: LensDisplay,
    /// When the lens draws.
    pub shown: LensShown,
}

/// Where a lens looks from.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LensView {
    /// From the active camera, along its view, as an optic in front of the eye.
    ActiveCamera,
    /// From a scene object's centre, along its facing (its local -Z), such as
    /// a security camera or a mirror.
    Object {
        #[schemars(length(min = 1, max = 128))]
        object: String,
    },
}

/// Which surface shows a lens's image.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LensDisplay {
    /// A picture in the middle of the screen, `screen_fraction` of the
    /// screen's shorter side across, as a scope's eyepiece.
    Overlay {
        #[schemars(range(min = 0.05, max = 1))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        screen_fraction: f32,
        /// How the picture is framed.
        eyepiece: Eyepiece,
    },
    /// A scene object's faces, such as a screen or a mirror's glass.
    Object {
        #[schemars(length(min = 1, max = 128))]
        object: String,
    },
}

/// How an overlay lens's picture is framed on the screen.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Eyepiece {
    /// The square picture alone, over the view.
    Square,
    /// A round picture, with the rest of the screen covered in an opaque
    /// surround, as looking through a tube.
    Round {
        /// The surround's colour, as red, green and blue from 0 to 255.
        surround_color: [u8; 3],
        /// Marks drawn over the picture.
        reticle: Reticle,
    },
}

/// Marks drawn over a round eyepiece's picture.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reticle {
    None,
    /// A PNG image, stretched over the eyepiece, whose transparent parts
    /// show the picture.
    Image {
        /// The image's path inside the project's assets folder, such as
        /// `textures/reticle.png`.
        #[schemars(length(min = 5, max = 256))]
        path: String,
    },
}

/// The lowest and highest magnification a lens may have, by its profile
/// or a run-time request.
pub const MAGNIFICATION: std::ops::RangeInclusive<f32> = 1.0..=100.0;

/// When a lens draws.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LensShown {
    Always,
    /// Only while the camera is in one view mode, such as an optic in `zoom`.
    FovMode {
        mode: FovMode,
    },
}

/// The smallest and largest side of a lens image, in pixels.
pub const TARGET_SIDE: std::ops::RangeInclusive<u32> = 16..=4096;

impl Lens {
    /// The lens's vertical field of view after magnification, in degrees:
    /// magnifying N times shrinks the tangent of half the angle N times.
    pub fn magnified_fov_degrees(&self) -> f32 {
        self.fov_degrees_at(self.magnification)
    }

    /// The lens's vertical field of view at `magnification`, as a run-time
    /// request sets it. See [`Self::magnified_fov_degrees`].
    pub fn fov_degrees_at(&self, magnification: f32) -> f32 {
        let half = (self.fov_degrees.to_radians() / 2.).tan() / magnification;
        (2. * half.atan()).to_degrees()
    }

    /// Whether the lens draws while the camera is in `mode`.
    pub fn shown_in(&self, mode: FovMode) -> bool {
        match self.shown {
            LensShown::Always => true,
            LensShown::FovMode { mode: shown } => shown == mode,
        }
    }

    /// The image's width over its height.
    pub fn aspect_ratio(&self) -> f32 {
        let [width, height] = self.target_size;
        width as f32 / height as f32
    }

    /// Where the lens camera is this frame: from the active camera, or from
    /// its object's centre and rotation.
    pub fn pose(&self, camera: (Vec3, Quat), object: Option<(Vec3, Quat)>) -> Option<(Vec3, Quat)> {
        match self.view {
            LensView::ActiveCamera => Some(camera),
            LensView::Object { .. } => object,
        }
    }
}

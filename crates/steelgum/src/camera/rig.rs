//! The authored shape of a camera rig: where the camera sits relative to
//! its subject, its fields of view and what it leaves out.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// One named camera rig.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rig {
    /// A stable ID, unique in the profile. Games and capture shots pick
    /// the rig by it.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// Where the camera sits and what it looks at.
    pub view: RigView,
    /// The field of view in each view mode.
    pub fov: FovModes,
    /// The near clipping plane, in metres. Small for a camera at the eye,
    /// so held items close to it are not cut.
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub near_clip: f32,
}

/// Where a rig's camera sits.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RigView {
    /// At the subject's eye, looking where the subject looks.
    FirstPerson(FirstPerson),
    /// Behind and beside the subject's eye, pulled in by walls.
    Shoulder(Shoulder),
    /// Circling a centre at a distance, such as an overview of a room.
    Orbit(Orbit),
}

/// A camera at the subject's eye.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FirstPerson {
    /// The point the camera sits at.
    pub eye: EyePoint,
    /// Right, up and back from the eye point in the view's frame, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub offset: [f32; 3],
    /// What this camera leaves out of the subject's own body, such as the
    /// inside of its head.
    pub hidden: HiddenParts,
}

/// Where a first-person camera's eye is.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EyePoint {
    /// The subject's eye height above its origin, as its body reports it
    /// each tick (for example per stance).
    Subject,
    /// A named joint of the subject's skeleton, such as `head`.
    Joint {
        #[schemars(length(min = 1, max = 128))]
        joint: String,
    },
}

/// Parts of the subject's own meshes one camera does not draw. Other
/// cameras and the lights still see them, so the body keeps its shadow.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HiddenParts {
    /// Named regions the game marks on meshes, such as `head`.
    #[schemars(length(max = 8))]
    pub regions: Vec<String>,
    /// Skeleton joints whose skinned geometry is left out, such as `head`
    /// and `neck`.
    #[schemars(length(max = 64))]
    pub joints: Vec<String>,
    /// A vertex bound to the hidden joints by at least this weight in all
    /// is hidden; a triangle with any hidden vertex is left out.
    #[schemars(range(min = 0.01, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub joint_weight: f32,
}

/// A camera behind and beside the subject's eye.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Shoulder {
    /// Right, up and back from the eye in the view's frame, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub offset: [f32; 3],
    /// The offset in the aim and zoom view modes, usually tighter.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub aim_offset: [f32; 3],
    /// How long the camera takes to move between the two offsets.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub aim_blend_seconds: f32,
    /// The lowest and highest view pitch the camera follows round the
    /// head, in degrees, up positive. Looking further turns the camera
    /// without moving it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub pitch_limits_degrees: [f32; 2],
    /// The radius of the sphere cast from the eye to the camera, in metres.
    /// The camera stops where the sphere first touches a surface, so the
    /// near plane never cuts into it.
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub probe_radius: f32,
    /// Walls pull the camera in at once; once clear it eases back out with
    /// this time constant.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub ease_out_seconds: f32,
    /// The nearest and farthest distance along the aim at which the camera
    /// converges on the first surface the aim meets, so the screen centre
    /// marks what the subject aims at.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub converge_metres: [f32; 2],
}

/// A camera circling a centre.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Orbit {
    /// The point the camera circles and looks at.
    pub center: OrbitCenter,
    /// From the centre to the camera, in metres.
    #[schemars(range(min = 0.1, max = 10000))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub distance: f32,
    /// Where the camera looks from round the centre: 0 looks towards -Z,
    /// 90 towards -X, as a shot's `yaw_degrees`.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub yaw_degrees: f32,
    /// How far above the centre the camera looks down from, in degrees.
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub pitch_degrees: f32,
    /// Add the subject's view yaw and pitch, so the orbit turns as the
    /// subject looks around.
    pub follows_view: bool,
    /// The lowest and highest pitch the orbit reaches, in degrees.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub pitch_limits_degrees: [f32; 2],
}

/// What an orbit circles.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OrbitCenter {
    /// The subject's origin, raised by `height` metres.
    Subject {
        #[schemars(range(min = -100, max = 100))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        height: f32,
    },
    /// A fixed point in the world.
    Point {
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        position: [f32; 3],
    },
}

/// The field of view in each view mode, and how long a change takes.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FovModes {
    /// Vertical field of view in the default mode, in degrees.
    #[schemars(range(min = 1, max = 170))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub default_degrees: f32,
    /// In the aim mode, such as raising a sight.
    #[schemars(range(min = 1, max = 170))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub aim_degrees: f32,
    /// In the zoom mode, such as looking through a magnified optic.
    #[schemars(range(min = 1, max = 170))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub zoom_degrees: f32,
    /// How long a change between modes or rigs takes.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub blend_seconds: f32,
}

/// A view mode a game switches, which picks the field of view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FovMode {
    /// The rig's ordinary view.
    Default,
    /// Aiming, such as raising sights; a shoulder rig also tightens in.
    Aim,
    /// Zoomed, such as a magnified optic; a shoulder rig tightens in.
    Zoom,
}

impl Rig {
    /// The regions of the subject's meshes this rig's camera leaves out.
    pub fn hidden_regions(&self) -> &[String] {
        match &self.view {
            RigView::FirstPerson(view) => &view.hidden.regions,
            RigView::Shoulder(_) | RigView::Orbit(_) => &[],
        }
    }
}

impl FovModes {
    pub fn degrees(&self, mode: FovMode) -> f32 {
        match mode {
            FovMode::Default => self.default_degrees,
            FovMode::Aim => self.aim_degrees,
            FovMode::Zoom => self.zoom_degrees,
        }
    }
}

impl FovMode {
    /// Whether the mode tightens a shoulder camera in.
    pub fn aiming(self) -> bool {
        match self {
            FovMode::Default => false,
            FovMode::Aim | FovMode::Zoom => true,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FovMode::Default => "default",
            FovMode::Aim => "aim",
            FovMode::Zoom => "zoom",
        }
    }
}

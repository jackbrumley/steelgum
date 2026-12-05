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
        /// What the camera does while the subject has no such joint, such
        /// as in a scene without a posed body.
        when_missing: WhenMissing,
    },
    /// The midpoint of two or more joints of the subject, such as both
    /// feet or both hands.
    Midpoint {
        #[schemars(length(min = 2, max = 8))]
        joints: Vec<String>,
        /// What the camera does while any of the joints is missing.
        when_missing: WhenMissing,
    },
    /// A named point the subject supplies each frame, such as an eye on a
    /// held item's sight line or the grip of a held item, from the game
    /// or an engine module that poses the body.
    SubjectPoint {
        #[schemars(length(min = 1, max = 64))]
        point: String,
        /// What the camera does while the subject does not supply it.
        when_missing: WhenMissing,
    },
    /// A point on a scene object the subject rides or uses, such as a
    /// vehicle, following the object's pose as the scene logic moves it.
    /// A game switches to it with a rig request; the subject stays put.
    Mount {
        /// The scene object's stable ID.
        #[schemars(length(min = 1, max = 128))]
        object: String,
        /// Right, up and back from the object's centre along its own axes,
        /// in metres.
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        offset: [f32; 3],
        /// Which way the camera looks from the mount.
        look: MountLook,
    },
}

/// Which way a mount eye looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MountLook {
    /// The subject's look, in the world, whichever way the mount turns.
    Subject,
    /// Along the mount's own facing; the subject's look is ignored.
    Mount,
    /// The subject's look turned with the mount, so a look of zero faces
    /// along the mount and the subject turns and tilts from there.
    MountAndSubject,
}

/// What an eye does while the subject lacks the joint, joints or point it
/// names, such as in a scene without a posed body.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WhenMissing {
    /// Report what is missing and leave the camera where it was.
    Error,
    /// Use the subject's eye height instead, and report that it does
    /// (`camera.eye` is `missing`).
    SubjectEye,
}

/// Where the camera's eye came from this frame, as runners publish it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EyeSource {
    /// The subject's origin raised by its eye height.
    Subject,
    /// A joint of the subject.
    Joint,
    /// The midpoint of several joints of the subject.
    Midpoint,
    /// A point the subject supplies this frame.
    SubjectPoint,
    /// The subject's eye height, because the joint, joints or subject
    /// point a rig names is missing.
    Missing,
    /// A point on a scene object.
    Mount,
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
    /// The eye point the camera pivots round and is offset from: the
    /// subject's eye, a joint, the midpoint of joints or a point the
    /// subject supplies. Not a mount.
    pub pivot: EyePoint,
    /// Right, up and back from the pivot in the view's frame, in metres.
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
    /// The time constant of the move from one converge distance to the
    /// next, eased by ratio so a near-to-far change takes as long as a
    /// far-to-near one: after this long the distance has covered about two
    /// thirds of the way. 0 follows the aim's hit at once.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub converge_seconds: f32,
    /// Closer to the eye than this, in metres, the camera is inside the
    /// subject's body: the runner hides the body and its regions from it
    /// and reports it. 0 never hides them.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub hide_subject_metres: f32,
    /// What the camera does when its own offset has no room: only pull in,
    /// or move to the best of other spots round the eye.
    pub fallback: ShoulderFallback,
}

/// The most fallback spots one shoulder rig may hold. Each costs a sphere
/// cast in a frame where the rig's own offset is blocked.
pub const MAX_SHOULDER_SPOTS: usize = 16;

/// What a shoulder camera does when a surface blocks its own offset.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShoulderFallback {
    /// Stay on the rig's own offset and pull in along the sphere cast.
    PullIn,
    /// Score the rig's own offset and the spots and move to the best one.
    Spots(ShoulderSpots),
}

/// Other spots round the eye a shoulder camera may take, and how it picks
/// and moves between them.
///
/// While the whole of the rig's own offset is clear the camera stays on it
/// and casts nothing more. Otherwise each spot is cast like the offset and
/// scored by the distance it keeps from the eye, how well it frames the
/// subject and its bonus; the camera moves to the highest score, the
/// earlier spot on a tie.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShoulderSpots {
    /// The candidate spots, in order of preference on a tie.
    #[schemars(length(min = 1, max = MAX_SHOULDER_SPOTS))]
    pub spots: Vec<ShoulderSpot>,
    /// Added to the score of the rig's own offset, so it wins whenever it
    /// keeps nearly as much room as a spot.
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub own_bonus: f32,
    /// Added to the score of the spot in use, so nearly equal spots do
    /// not flicker.
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub stay_bonus: f32,
    /// Below this distance from the eye the camera sits inside the
    /// subject's body: a spot that keeps less scores below any spot that
    /// keeps more.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub inside_metres: f32,
    /// The direction, right, up and back in the view's frame, a spot
    /// frames the subject best from. A spot scores the dot product of its
    /// direction with this axis, from 0 to 1, times `framing_weight`.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub framing_axis: [f32; 3],
    /// How much framing counts against the distance kept, which scores
    /// from -1 (at the eye) to 1 (the rig's full offset).
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub framing_weight: f32,
    /// The time constant of the move from one spot to another: after this
    /// long the camera has covered about two thirds of the way.
    #[schemars(range(min = 0, max = 5))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub move_seconds: f32,
}

/// One fallback spot of a shoulder camera.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ShoulderSpot {
    /// A stable ID, unique in the rig, such as `left` or `overhead`.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// Right, up and back from the eye in the view's frame, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub offset: [f32; 3],
    /// The offset in the aim and zoom view modes.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub aim_offset: [f32; 3],
    /// Added to the spot's score, to favour or disfavour it.
    #[schemars(range(min = -10, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub bonus: f32,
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
    /// How far the camera and its look sit to the right of the centre, as
    /// a share of the distance, so the centre is framed off to one side.
    /// Negative frames it to the right.
    #[schemars(range(min = -2, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub framing_offset: f32,
    /// The nearest and farthest distance a run-time orbit request may ask
    /// for, in metres. Equal to `distance` at both ends, it stays fixed.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub distance_limits_metres: [f32; 2],
    /// What the camera does when a surface lies between it and the centre.
    pub pull_in: OrbitPullIn,
}

/// What an orbit camera does when a surface lies between it and its centre.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum OrbitPullIn {
    /// Nothing: the camera stays at its distance, behind any wall.
    None,
    /// Cast a sphere from the centre and stop the camera where it first
    /// touches what blocks cameras.
    Sphere {
        /// The sphere's radius in metres.
        #[schemars(range(min = 0.01, max = 2))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        radius: f32,
    },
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
    /// A point that turns with the subject's facing: `offset` right, up
    /// and back from its origin, turned by its look's yaw.
    Facing {
        #[serde(serialize_with = "crate::json_text::stored_f32::array")]
        offset: [f32; 3],
    },
    /// An eye point, as a first-person rig places its eye: the subject's
    /// eye, one of its joints such as a hand, or a point on a scene object.
    Eye { eye: EyePoint },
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

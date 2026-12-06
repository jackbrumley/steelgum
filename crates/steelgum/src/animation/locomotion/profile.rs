//! The `steelgum.locomotion-profile` document: how a body moves its limbs
//! as it walks, runs, crouches, crawls, jumps and climbs.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::animation::figure::FigurePoint;
use crate::animation::ik::Feet;
use crate::character::MotionPhase;
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, NamedFile, Problem, Scope, TextLayout,
    Unheaded,
};

/// The registered kind ID, also written at the top of every profile.
pub const LOCOMOTION_PROFILE_KIND: KindId = KindId::new("steelgum.locomotion-profile");
const LOCOMOTION_PROFILE_VERSION: u32 = 1;
/// The most stance gaits or postures one profile may hold.
pub const MAX_GAITS: usize = 16;
/// The most points in one speed table.
pub const MAX_TABLE_POINTS: usize = 32;

/// A value that changes with ground speed: `[speed, value]` points in
/// increasing speed, joined by straight lines and held beyond both ends.
pub type SpeedTable = Vec<[f32; 2]>;

/// How one biped body animates its movement.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LocomotionProfile {
    /// Always `steelgum.locomotion-profile`.
    pub kind: String,
    pub version: u32,
    /// The figure standing at rest, which sets the limb lengths.
    pub figure: RestFigure,
    pub easing: Easing,
    pub hips: Hips,
    /// Cadence rises by this share at a pure side step relative to the
    /// hips, for shorter steps.
    #[schemars(range(min = 0, max = 4))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub lateral_cadence: f32,
    pub feet: Feet,
    pub head: HeadLook,
    /// Seconds to blend from one stance's or posture's pose to the next,
    /// such as standing to crouching. 0 changes at once.
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub blend_seconds: f32,
    /// The gait of each character stance, by the character profile's
    /// stance ID.
    #[schemars(length(min = 1, max = MAX_GAITS))]
    pub stances: Vec<StanceGait>,
    /// Fixed poses, such as a tuck for a jump.
    #[schemars(length(max = MAX_GAITS))]
    pub postures: Vec<Posture>,
    /// The posture each character motion phase shows instead of the gait.
    /// A phase without one keeps the stance's gait.
    #[schemars(length(max = 4))]
    pub phases: Vec<PhasePosture>,
}

/// Each figure point at rest, standing on the origin facing -Z, in metres.
/// Points on the body's left have negative X.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RestFigure {
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub pelvis: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub lower_spine: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub chest: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub neck: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub head: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub shoulder_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub elbow_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub wrist_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub shoulder_right: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub elbow_right: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub wrist_right: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub hip_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub knee_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub ankle_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub hip_right: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub knee_right: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub ankle_right: [f32; 3],
}

/// Seconds for the eased values to close most of the gap to where the
/// body is going: `1 - exp(-1)` of it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Easing {
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub speed_seconds: f32,
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub heading_seconds: f32,
    #[schemars(range(min = 0.001, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub turn_seconds: f32,
}

/// How the hips turn toward the travel, so a fast side step crosses the
/// legs instead of splitting them, and when the legs step backward.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hips {
    /// The share of the travel's angle off the facing the hips turn by.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub turn_share: f32,
    /// The most the hips turn, in degrees.
    #[schemars(range(min = 0, max = 90))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub max_turn_degrees: f32,
    /// The speed by which the hips turn fully, in metres per second.
    /// Standing still, they face ahead.
    #[schemars(range(min = 0.01, max = 100))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub full_turn_speed: f32,
    /// Travel further off the facing than this, in degrees, steps
    /// backward, and nearer than `forward_within_degrees` forward again.
    /// The gap keeps a side step from flipping between the two.
    #[schemars(range(min = 0, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub backward_beyond_degrees: f32,
    #[schemars(range(min = 0, max = 180))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub forward_within_degrees: f32,
}

/// How far the head point moves as the head turns and nods on the body.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HeadLook {
    /// The head point's swing round the neck as the head turns, in metres.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub turn_metres: f32,
    /// The head point's rise as the head looks up, in metres.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub nod_metres: f32,
}

/// One character stance's gait.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StanceGait {
    /// The character profile's stance ID, such as `stand` or `crouch`.
    #[schemars(length(min = 1, max = 64))]
    pub stance: String,
    pub gait: Gait,
}

/// How a stance moves.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Gait {
    /// On the feet: each foot plants for part of the cycle and swings
    /// forward for the rest, from a slow walk to a sprint.
    Stride(Box<Stride>),
    /// On the ground: elbows and knees reach in turn, the left arm with the
    /// right leg.
    Crawl(Box<Crawl>),
}

/// A gait on the feet.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Stride {
    /// Stride cycles per second, by ground speed. Stride length is speed
    /// over cadence, so a planted foot keeps pace with the ground.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub cadence: SpeedTable,
    /// The share of the cycle each foot is on the ground, by speed: above
    /// a half walks, below runs with both feet off the ground between steps.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub duty: SpeedTable,
    /// The duty at which running begins and the duty at which it is full,
    /// for the arms' lift and the pelvis bob's flip.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub run_between_duty: [f32; 2],
    /// The speed by which the gait is fully under way, in metres per second.
    #[schemars(range(min = 0.01, max = 100))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub under_way_speed: f32,
    /// The pelvis height standing still, and how far it sits back of the
    /// body's centre, in metres.
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub pelvis_height: f32,
    #[schemars(range(min = -2, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub seat: f32,
    /// The ankle's height above the ground with the foot level, in metres.
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub ankle_height: f32,
    /// The right hip from the pelvis: outward, up and back. The left mirrors it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub hip: [f32; 3],
    /// The ankles standing still.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub still_left: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub still_right: [f32; 3],
    /// The ankles' distance either side of the centre line while moving,
    /// what a pure side step adds to it, and how far ahead of the hips the
    /// stride centres, in metres.
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub width: f32,
    #[schemars(range(min = 0, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub side_step_width: f32,
    #[schemars(range(min = -2, max = 2))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub lead: f32,
    /// Where the planted foot sits behind the middle of its stance, as a
    /// share of the stance length: feet push off behind the body.
    #[schemars(range(min = -1, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub plant_behind: f32,
    /// How far a swinging foot arcs outward to pass the other leg, in metres.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub swing_out: f32,
    /// The knee's bend direction from the hip, on the right leg: outward,
    /// up and forward (-Z). The left mirrors it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub knee_pole: [f32; 3],
    /// Pelvis lowering, bob amplitude and foot lift by speed, in metres.
    pub sway: Sway,
    /// The lower spine, chest, neck and head from the pelvis.
    pub torso: Torso,
    /// The share of the pelvis bob the chest and above keep out of: 0 bobs
    /// with the pelvis, 1 holds still.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub spine_steady: f32,
    /// The share of the pelvis twist the shoulders turn back against.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub counter_twist: f32,
    /// Lean into the travel, in metres forward per metre up the spine, by
    /// speed; backward travel leans by `backward_lean_share` of it.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub lean: SpeedTable,
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub backward_lean_share: f32,
    /// The right shoulder from the chest. The left mirrors it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub shoulder: [f32; 3],
    pub arms: Arms,
    /// The quieter build used while the body steadies a held item, such as
    /// at the aim: the pelvis drops and bobs less and the torso leans less.
    pub steady: Steady,
}

/// The pelvis and feet over the cycle.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Sway {
    /// Pelvis lowering by speed, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub drop: SpeedTable,
    /// Pelvis bob amplitude by speed, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub bob: SpeedTable,
    /// Swinging foot lift by speed, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub lift: SpeedTable,
    /// Pelvis sway over the stance foot and swing-side hip drop at walking
    /// pace, in metres.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub side_metres: f32,
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub hip_drop_metres: f32,
    /// The pelvis twist with the stride, in degrees.
    #[schemars(range(min = 0, max = 45))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub twist_degrees: f32,
}

/// Torso points from the pelvis, in metres.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Torso {
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub lower_spine: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub chest: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub neck: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub head: [f32; 3],
}

impl Torso {
    pub fn points(&self) -> [(FigurePoint, [f32; 3]); 4] {
        [
            (FigurePoint::LowerSpine, self.lower_spine),
            (FigurePoint::Chest, self.chest),
            (FigurePoint::Neck, self.neck),
            (FigurePoint::Head, self.head),
        ]
    }
}

/// Empty hands, swinging against their own side's leg.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Arms {
    /// The right wrist from its shoulder at rest. The left mirrors it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub reach: [f32; 3],
    /// What a full run adds to the reach, bending the arms.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub run_reach: [f32; 3],
    /// The wrists' swing either way by speed, in metres.
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub swing: SpeedTable,
    /// The right elbow's bend direction: outward, up and back. The left
    /// mirrors it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub elbow_pole: [f32; 3],
}

/// The steadier build for holding an item still while moving.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Steady {
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub drop: SpeedTable,
    #[serde(serialize_with = "crate::json_text::stored_f32::arrays")]
    pub bob: SpeedTable,
    /// The share of the lean kept.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub lean_share: f32,
}

/// A gait lying on the front, head up.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Crawl {
    /// Crawl cycles per second, whatever the speed.
    #[schemars(range(min = 0.01, max = 20))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub cadence: f32,
    /// The speed by which the crawl is fully under way, in metres per second.
    #[schemars(range(min = 0.01, max = 100))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub under_way_speed: f32,
    /// The pelvis height lying still, in metres.
    #[schemars(range(min = 0, max = 10))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub pelvis_height: f32,
    /// The lower spine, chest, neck and head from the pelvis.
    pub torso: Torso,
    /// The pelvis's side sway over the cycle, in metres, and the share of
    /// it the lower spine, chest, neck and head take.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub sway_metres: f32,
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub torso_sway: [f32; 4],
    /// The right shoulder from the chest, and the right hip from the
    /// pelvis. The left mirrors them.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub shoulder: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub hip: [f32; 3],
    /// Where the right wrist reaches: `start` across, up from the ground
    /// and ahead of the chest; `reach` added at full reach.
    pub wrist: CrawlReach,
    /// Where the right ankle reaches: `start` across, up from the ground
    /// and behind the hip; `reach` added with the leg fully drawn up.
    pub ankle: CrawlReach,
}

/// One limb's reach over the crawl cycle.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CrawlReach {
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub start: [f32; 3],
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub reach: [f32; 3],
    /// The share of `reach` held lying still.
    #[schemars(range(min = 0, max = 1))]
    #[serde(serialize_with = "crate::json_text::stored_f32::value")]
    pub still: f32,
    /// The right limb's bend direction. The left mirrors it.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub pole: [f32; 3],
}

/// A fixed pose: offsets from the rest figure.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Posture {
    /// A stable ID, such as `tuck`.
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    #[schemars(length(max = 17))]
    pub offsets: Vec<PointOffset>,
}

/// One figure point moved from rest, in metres.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointOffset {
    pub point: FigurePoint,
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub offset: [f32; 3],
}

/// The posture a character motion phase shows.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PhasePosture {
    pub phase: MotionPhase,
    /// A posture ID from `postures`.
    pub posture: String,
}

impl LocomotionProfile {
    pub fn gait(&self, stance: &str) -> Option<&Gait> {
        self.stances
            .iter()
            .find(|gait| gait.stance == stance)
            .map(|gait| &gait.gait)
    }

    pub fn posture(&self, id: &str) -> Option<&Posture> {
        self.postures.iter().find(|posture| posture.id == id)
    }

    /// The posture `phase` shows, if any.
    pub fn phase_posture(&self, phase: MotionPhase) -> Option<&Posture> {
        self.phases
            .iter()
            .find(|entry| entry.phase == phase)
            .and_then(|entry| self.posture(&entry.posture))
    }
}

impl EngineKind for LocomotionProfile {
    const ID: KindId = LOCOMOTION_PROFILE_KIND;
    const VERSION: u32 = LOCOMOTION_PROFILE_VERSION;
    const LABEL: &'static str = "Locomotion profile";
    const DESCRIPTION: &'static str = "How a biped body animates its movement: the rest figure, a gait per character stance (a stride on the feet with cadence, duty, pelvis sway, torso lean and arm swing by speed, or a crawl), foot roll, head look, fixed postures for motion phases such as a jump, and the blend time between them. It reads the character's velocity, facing, stance and motion phase.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        Vec::new()
    }

    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        super::checks::check(self)
    }

    /// A locomotion profile names no files.
    fn named_files(&self) -> Vec<NamedFile> {
        Vec::new()
    }
}

//! Retargeting: rig maps that drive any skeleton's joints from the biped
//! figure, so one locomotion profile animates bodies with different joint
//! names and proportions.
//!
//! A document of the registered kind `steelgum.rig-map` ([`RigMap`]),
//! listed in `steelgum.json` `data_documents`, says where each figure point
//! sits on a skeleton at rest (`anchors`) and which figure segment drives
//! each joint (`joints`). [`RigSolver`] checks the map against a skeleton
//! and turns posed figures into that skeleton's poses. Joints the map does
//! not drive keep their rest transform relative to their parent, as fingers
//! and twist joints do. Joints match by name, so a map serves every
//! skeleton that shares the names, as clips do.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::figure::{Digit, FigurePoint, Segment, Side};
use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Migration, NamedFile, Problem, Scope, TextLayout,
    Unheaded,
};

mod hands;
mod migrations;
mod solve;

pub use hands::{Contact, Detail, HandPose, Reach, hand_basis};
pub use solve::{RigSolver, SolveError};

/// The registered kind ID, also written at the top of every rig map.
pub const RIG_MAP_KIND: KindId = KindId::new("steelgum.rig-map");
const RIG_MAP_VERSION: u32 = 2;
/// The most joints one map may drive.
pub const MAX_DRIVEN_JOINTS: usize = 512;

/// How a skeleton follows the biped figure.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RigMap {
    /// Always `steelgum.rig-map`.
    pub kind: String,
    pub version: u32,
    /// Which way the skeleton's model faces at rest. A glTF model faces
    /// +Z; the figure always faces -Z, so a +Z model is turned half round
    /// to fit it and its poses are turned back.
    pub forward: ModelForward,
    /// Where each of the seventeen figure points sits on the skeleton at
    /// rest, in the model's space. Its left side must be on the side
    /// `forward` puts it: -X for -Z, +X for +Z.
    #[schemars(length(min = 17, max = 17))]
    pub anchors: Vec<Anchor>,
    /// Stand the lower spine, chest, neck and head straight above the
    /// pelvis in the rest figure, as a figure's spine stacks.
    pub stack_spine: bool,
    /// The joints the figure drives, by name.
    #[schemars(length(min = 1, max = MAX_DRIVEN_JOINTS))]
    pub joints: Vec<DrivenJoint>,
}

/// The direction a skeleton's model faces at rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModelForward {
    /// Faces -Z, as the figure does.
    NegativeZ,
    /// Faces +Z, as glTF models do.
    PositiveZ,
}

/// A figure point's place on the skeleton at rest.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub point: FigurePoint,
    /// The joints whose rest positions it sits between: one joint, or the
    /// middle of several, such as the chest between the collarbones.
    #[schemars(length(min = 1, max = 8))]
    pub joints: Vec<String>,
    /// Added to that position, in metres, such as the head's top above
    /// the head joint.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub offset: [f32; 3],
}

/// One joint and what moves it.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrivenJoint {
    #[schemars(length(min = 1, max = 256))]
    pub joint: String,
    pub driver: Driver,
}

/// How a joint follows the figure.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Driver {
    /// Rigid with one segment: the segment's turn and move from rest.
    Segment { segment: Segment },
    /// The turn `share` of the way from one segment's to another's, about
    /// a figure point, such as a neck that bends halfway between the chest
    /// and the head.
    Blend {
        segments: [Segment; 2],
        #[schemars(range(min = 0, max = 1))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        share: f32,
        pivot: FigurePoint,
    },
    /// A collarbone: the spine's turn, then the swing that points it from
    /// the chest to its shoulder, so it never rolls as the shoulders lift.
    Collar { side: Side },
    /// A foot: level and facing the hips' forward while the shin stands
    /// upright, tilting with a shin that leans past the ankle's flex, and
    /// following a lying shin. The flex comes from the locomotion
    /// profile's `feet`.
    Foot { side: Side },
    /// A hand: rigid with its forearm, or turned to a held item's hand
    /// frame when it holds one. The middle finger's base knuckle gives the
    /// hand's length, and the index and little fingers' base knuckles its
    /// width, so the hand knows which way its fingers point and its palm
    /// faces.
    Hand {
        side: Side,
        #[schemars(length(min = 1, max = 256))]
        middle: String,
        #[schemars(length(min = 1, max = 256))]
        index: String,
        #[schemars(length(min = 1, max = 256))]
        little: String,
    },
    /// A forearm: rigid with its segment, then twisted `twist` of the way
    /// toward its hand's turn about the forearm, as the forearm's two
    /// bones share a wrist's roll.
    Forearm {
        side: Side,
        #[schemars(range(min = 0, max = 1))]
        #[serde(serialize_with = "crate::json_text::stored_f32::value")]
        twist: f32,
    },
    /// One knuckle of a digit: it curls toward the palm about the hand's
    /// bend axis, from its parent joint, and reaches for the digit's
    /// contact point when a held item names one. A digit's knuckles are
    /// its joints in skeleton order.
    Finger { side: Side, digit: Digit },
}

impl EngineKind for RigMap {
    const ID: KindId = RIG_MAP_KIND;
    const VERSION: u32 = RIG_MAP_VERSION;
    const LABEL: &'static str = "Rig map";
    const DESCRIPTION: &'static str = "How a skeleton's joints follow the biped figure that locomotion poses: where each figure point sits on the skeleton at rest, and which figure segment, blend of segments, collarbone or foot rule drives each joint. Joints match by name; joints it does not drive keep their rest transform relative to their parent.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        vec![Migration {
            from: 1,
            upgrade: migrations::hand_drivers,
        }]
    }

    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        check(self)
    }

    /// A rig map names joints, not files: it serves any skeleton with them.
    fn named_files(&self) -> Vec<NamedFile> {
        Vec::new()
    }
}

/// A rig map by its `data_documents` ID or project path, loaded and checked.
pub fn load_map(root: &std::path::Path, name: &str) -> Result<RigMap, String> {
    super::load_document(root, name)
}

/// Every figure point is anchored once, and each joint is driven once.
fn check(map: &RigMap) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut add = |pointer: String, message: String| problems.push(Problem { pointer, message });
    let mut anchored = BTreeSet::new();
    for (index, anchor) in map.anchors.iter().enumerate() {
        if !anchored.insert(anchor.point) {
            add(
                format!("/anchors/{index}/point"),
                format!("{:?} is anchored twice", anchor.point),
            );
        }
    }
    for point in FigurePoint::ALL {
        if !anchored.contains(&point) {
            add("/anchors".into(), format!("has no anchor for {point:?}"));
        }
    }
    let mut driven = BTreeSet::new();
    for (index, joint) in map.joints.iter().enumerate() {
        if !driven.insert(joint.joint.as_str()) {
            add(
                format!("/joints/{index}/joint"),
                format!("{:?} is driven twice", joint.joint),
            );
        }
        if joint.joint.trim().is_empty() || joint.joint.chars().any(char::is_control) {
            add(
                format!("/joints/{index}/joint"),
                "needs a joint name without control characters".into(),
            );
        }
    }
    check_hands(map, &mut add);
    problems
}

/// Each side has at most one hand, and forearms and fingers have one.
fn check_hands(map: &RigMap, add: &mut impl FnMut(String, String)) {
    let hand_of = |side: Side| {
        map.joints
            .iter()
            .filter(|joint| matches!(joint.driver, Driver::Hand { side: of, .. } if of == side))
            .count()
    };
    for (index, joint) in map.joints.iter().enumerate() {
        let side = match joint.driver {
            Driver::Hand { side, .. } if hand_of(side) > 1 => {
                add(
                    format!("/joints/{index}/driver"),
                    format!("is a second {side:?} hand"),
                );
                continue;
            }
            Driver::Forearm { side, .. } | Driver::Finger { side, .. } => side,
            _ => continue,
        };
        if hand_of(side) == 0 {
            add(
                format!("/joints/{index}/driver"),
                format!("needs a hand driver on the {side:?} side to follow"),
            );
        }
    }
}

#[cfg(test)]
mod tests;

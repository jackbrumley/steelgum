//! Test skeletons shaped like a figure in two naming schemes, and the
//! example rig map renamed for each, shared by the retarget and bake tests.

use std::path::Path;

use glam::Vec3;
use serde_json::Value;

use super::figure::{Figure, FigurePoint, Side};
use super::locomotion::LocomotionProfile;
use super::retarget::RigMap;
use super::{Joint, Skeleton, Transform};
use crate::kinds::{KindContext, NamedFiles};

const EXAMPLE: &str = include_str!("../../../../schemas/steelgum.rig-map/example.json");
const LOCOMOTION: &str =
    include_str!("../../../../schemas/steelgum.locomotion-profile/example.json");

pub(crate) fn locomotion() -> LocomotionProfile {
    load(LOCOMOTION)
}

pub(crate) fn example_map() -> RigMap {
    load(EXAMPLE)
}

pub(crate) fn load<T: crate::kinds::EngineKind>(text: &str) -> T {
    let value: Value = serde_json::from_str(text).expect("the example parses");
    let context = KindContext {
        root: Path::new("."),
        document: Path::new("document.json"),
        named_files: NamedFiles::Skip,
    };
    crate::kinds::load(value, &context).expect("the example is valid")
}

/// A skeleton from `(name, parent, position)` rows in parent order, with
/// every joint unrotated, as a modelling tool exports a T-less rig.
fn skeleton(rows: &[(&str, Option<&str>, Vec3)]) -> Skeleton {
    let index = |name: &str| rows.iter().position(|row| row.0 == name);
    let joints = rows
        .iter()
        .map(|(name, parent, position)| {
            let parent = parent.and_then(index);
            let from = parent.map_or(Vec3::ZERO, |parent| rows[parent].2);
            Joint {
                name: (*name).to_owned(),
                parent,
                rest: Transform {
                    translation: *position - from,
                    ..Transform::IDENTITY
                },
            }
        })
        .collect();
    Skeleton::new(joints).expect("the test skeleton is valid")
}

/// Joint names for each figure point and side in one naming scheme.
pub(crate) struct Names {
    pub(crate) root: &'static str,
    pub(crate) pelvis: &'static str,
    pub(crate) spine: [&'static str; 3],
    pub(crate) neck: &'static str,
    pub(crate) head: &'static str,
    /// Collar, upper arm, forearm, hand, finger; then thigh, shin, foot, toe.
    pub(crate) arm: fn(Side) -> [String; 5],
    pub(crate) leg: fn(Side) -> [String; 4],
}

pub(crate) const ENGINE: Names = Names {
    root: "Root",
    pelvis: "pelvis",
    spine: ["spine_01", "spine_02", "spine_03"],
    neck: "neck_01",
    head: "head",
    arm: |side| {
        let s = if side == Side::Left { "l" } else { "r" };
        ["clavicle", "upperarm", "lowerarm", "hand", "index_01"].map(|stem| format!("{stem}_{s}"))
    },
    leg: |side| {
        let s = if side == Side::Left { "l" } else { "r" };
        ["thigh", "calf", "foot", "ball"].map(|stem| format!("{stem}_{s}"))
    },
};

pub(crate) const OTHER: Names = Names {
    root: "Armature",
    pelvis: "Hips",
    spine: ["Spine", "Spine1", "Spine2"],
    neck: "Neck",
    head: "Head",
    arm: |side| {
        let s = if side == Side::Left { "Left" } else { "Right" };
        ["Shoulder", "Arm", "ForeArm", "Hand", "HandIndex1"].map(|stem| format!("{s}{stem}"))
    },
    leg: |side| {
        let s = if side == Side::Left { "Left" } else { "Right" };
        ["UpLeg", "Leg", "Foot", "ToeBase"].map(|stem| format!("{s}{stem}"))
    },
};

/// A skeleton shaped like `figure` scaled by `scale`, named by `names`.
pub(crate) fn body(names: &Names, figure: &Figure, scale: f32) -> Skeleton {
    let at = |point: FigurePoint| figure[point] * scale;
    let pelvis = at(FigurePoint::Pelvis);
    let lower = at(FigurePoint::LowerSpine);
    let chest = at(FigurePoint::Chest);
    let mut rows: Vec<(String, Option<String>, Vec3)> = vec![
        (names.root.into(), None, Vec3::ZERO),
        (names.pelvis.into(), Some(names.root.into()), pelvis),
        (
            names.spine[0].into(),
            Some(names.pelvis.into()),
            pelvis.lerp(lower, 0.5),
        ),
        (names.spine[1].into(), Some(names.spine[0].into()), lower),
        (
            names.spine[2].into(),
            Some(names.spine[1].into()),
            lower.lerp(chest, 0.6),
        ),
        (
            names.neck.into(),
            Some(names.spine[2].into()),
            at(FigurePoint::Neck),
        ),
        (
            names.head.into(),
            Some(names.neck.into()),
            at(FigurePoint::Head) - Vec3::Y * 0.1 * scale,
        ),
    ];
    for side in Side::BOTH {
        let [collar, upper, fore, hand, finger] = (names.arm)(side);
        let [shoulder, elbow, wrist] = side.arm().map(at);
        rows.push((
            collar.clone(),
            Some(names.spine[2].into()),
            chest + Vec3::X * side.sign() * 0.04,
        ));
        rows.push((upper.clone(), Some(collar), shoulder));
        rows.push((fore.clone(), Some(upper), elbow));
        rows.push((hand.clone(), Some(fore), wrist));
        rows.push((finger, Some(hand), wrist - Vec3::Y * 0.08 * scale));
        let [thigh, shin, foot, toe] = (names.leg)(side);
        let [hip, knee, ankle] = side.leg().map(at);
        rows.push((thigh.clone(), Some(names.pelvis.into()), hip));
        rows.push((shin.clone(), Some(thigh), knee));
        rows.push((foot.clone(), Some(shin), ankle));
        rows.push((toe, Some(foot), ankle + Vec3::new(0., -0.05, -0.12) * scale));
    }
    let rows: Vec<(&str, Option<&str>, Vec3)> = rows
        .iter()
        .map(|(name, parent, position)| (name.as_str(), parent.as_deref(), *position))
        .collect();
    skeleton(&rows)
}

/// The example map with its joint names swapped into `names`.
pub(crate) fn map_for(names: &Names) -> RigMap {
    let list = |names: &Names| {
        let mut list: Vec<String> = vec![
            names.root.into(),
            names.pelvis.into(),
            names.spine[0].into(),
            names.spine[1].into(),
            names.spine[2].into(),
            names.neck.into(),
            names.head.into(),
        ];
        for side in Side::BOTH {
            list.extend((names.arm)(side));
            list.extend((names.leg)(side));
        }
        list
    };
    let renames: Vec<(String, String)> = list(&ENGINE).into_iter().zip(list(names)).collect();
    let rename = |name: &mut String| {
        if let Some((_, to)) = renames.iter().find(|(from, _)| from == name) {
            *name = to.clone();
        }
    };
    // The test bodies face -Z, as the figure does; the example's MPFB body
    // is a glTF model facing +Z.
    let mut map = example_map();
    map.forward = crate::animation::retarget::ModelForward::NegativeZ;
    for anchor in &mut map.anchors {
        anchor.joints.iter_mut().for_each(rename);
    }
    for joint in &mut map.joints {
        rename(&mut joint.joint);
    }
    map
}

//! The rules of a locomotion profile that its schema cannot state, and the
//! check of a profile against the character profile it animates.

use std::collections::BTreeSet;

use super::profile::{Crawl, Gait, LocomotionProfile, MAX_TABLE_POINTS, SpeedTable, Stride};
use crate::animation::figure::Segment;
use crate::character::{CharacterProfile, MotionPhase};
use crate::identity::valid_label;
use crate::kinds::Problem;

/// The shortest limb segment a rest figure may have, in metres.
const MIN_SEGMENT: f32 = 0.01;

#[derive(Default)]
struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, pointer: impl Into<String>, message: impl Into<String>) {
        self.0.push(Problem {
            pointer: pointer.into(),
            message: message.into(),
        });
    }
}

/// Every problem with a profile, each at the JSON Pointer of its value.
pub(super) fn check(profile: &LocomotionProfile) -> Vec<Problem> {
    let mut problems = Problems::default();
    check_figure(profile, &mut problems);
    check_ids(profile, &mut problems);
    let [from, to] = profile.feet.level_between;
    if from >= to {
        problems.add(
            "/feet/level_between",
            "needs the lower steepness first, below the higher",
        );
    }
    let [from, to] = profile.feet.knee_slack_degrees;
    if from >= to {
        problems.add(
            "/feet/knee_slack_degrees",
            "needs the smaller bend first, below the larger",
        );
    }
    if profile.hips.forward_within_degrees > profile.hips.backward_beyond_degrees {
        problems.add(
            "/hips/forward_within_degrees",
            "must not be beyond backward_beyond_degrees, or a side step flips between forward and backward",
        );
    }
    for (index, entry) in profile.stances.iter().enumerate() {
        let pointer = format!("/stances/{index}/gait");
        match &entry.gait {
            Gait::Stride(stride) => check_stride(stride, &pointer, &mut problems),
            Gait::Crawl(crawl) => check_crawl(crawl, &pointer, &mut problems),
        }
    }
    problems.0
}

/// The profile's stances each name a stance of `character`, and every
/// stance the character can take has a gait.
pub fn check_character(profile: &LocomotionProfile, character: &CharacterProfile) -> Vec<Problem> {
    let mut problems = Problems::default();
    for (index, entry) in profile.stances.iter().enumerate() {
        if character.stance(&entry.stance).is_none() {
            problems.add(
                format!("/stances/{index}/stance"),
                format!(
                    "the character profile has no stance {:?}; its stances are {}",
                    entry.stance,
                    stance_list(character)
                ),
            );
        }
    }
    for stance in &character.stances {
        if profile.gait(&stance.id).is_none() {
            problems.add(
                "/stances",
                format!("has no gait for the character's stance {:?}", stance.id),
            );
        }
    }
    problems.0
}

fn stance_list(character: &CharacterProfile) -> String {
    character
        .stances
        .iter()
        .map(|stance| stance.id.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn check_figure(profile: &LocomotionProfile, problems: &mut Problems) {
    let rest = super::rest_figure(&profile.figure);
    for segment in Segment::ALL {
        if rest.length(segment).is_nan() || rest.length(segment) < MIN_SEGMENT {
            let [start, end] = segment.ends();
            problems.add(
                "/figure",
                format!(
                    "the {segment:?} segment from {start:?} to {end:?} is shorter than {MIN_SEGMENT} m"
                ),
            );
        }
    }
}

fn check_ids(profile: &LocomotionProfile, problems: &mut Problems) {
    let mut stances = BTreeSet::new();
    for (index, entry) in profile.stances.iter().enumerate() {
        let pointer = format!("/stances/{index}/stance");
        if !valid_label(&entry.stance) {
            problems.add(
                &pointer,
                "must be a stable ID: lowercase letters, digits, - and _",
            );
        }
        if !stances.insert(entry.stance.as_str()) {
            problems.add(pointer, format!("{:?} has two gaits", entry.stance));
        }
    }
    let mut postures = BTreeSet::new();
    for (index, posture) in profile.postures.iter().enumerate() {
        let pointer = format!("/postures/{index}/id");
        if !valid_label(&posture.id) {
            problems.add(
                &pointer,
                "must be a stable ID: lowercase letters, digits, - and _",
            );
        }
        if !postures.insert(posture.id.as_str()) {
            problems.add(pointer, format!("two postures are named {:?}", posture.id));
        }
        let mut points = BTreeSet::new();
        for (at, offset) in posture.offsets.iter().enumerate() {
            if !points.insert(offset.point) {
                problems.add(
                    format!("/postures/{index}/offsets/{at}/point"),
                    "moves a point the posture already moves",
                );
            }
        }
    }
    let mut phases = BTreeSet::new();
    for (index, entry) in profile.phases.iter().enumerate() {
        if entry.phase == MotionPhase::Grounded {
            problems.add(
                format!("/phases/{index}/phase"),
                "grounded always shows the stance's gait",
            );
        }
        if !phases.insert(format!("{:?}", entry.phase)) {
            problems.add(format!("/phases/{index}/phase"), "has a posture already");
        }
        if profile.posture(&entry.posture).is_none() {
            problems.add(
                format!("/phases/{index}/posture"),
                format!("names no posture in postures: {:?}", entry.posture),
            );
        }
    }
}

fn check_stride(stride: &Stride, pointer: &str, problems: &mut Problems) {
    let tables: [(&str, &SpeedTable); 8] = [
        ("cadence", &stride.cadence),
        ("duty", &stride.duty),
        ("sway/drop", &stride.sway.drop),
        ("sway/bob", &stride.sway.bob),
        ("sway/lift", &stride.sway.lift),
        ("lean", &stride.lean),
        ("arms/swing", &stride.arms.swing),
        ("steady/drop", &stride.steady.drop),
    ];
    for (name, table) in tables {
        check_table(table, &format!("{pointer}/{name}"), problems);
    }
    check_table(
        &stride.steady.bob,
        &format!("{pointer}/steady/bob"),
        problems,
    );
    if stride
        .cadence
        .iter()
        .any(|[_, value]| value.is_nan() || *value <= 0.)
    {
        problems.add(
            format!("{pointer}/cadence"),
            "needs more than 0 cycles a second at every speed",
        );
    }
    if stride
        .duty
        .iter()
        .any(|[_, value]| !(0.05..=0.95).contains(value))
    {
        problems.add(
            format!("{pointer}/duty"),
            "needs a share from 0.05 to 0.95 at every speed",
        );
    }
    let [start, full] = stride.run_between_duty;
    if start.is_nan() || full.is_nan() || start <= full {
        problems.add(
            format!("{pointer}/run_between_duty"),
            "needs the duty where running starts first, above the duty where it is full",
        );
    }
    for (name, value) in [
        ("knee_pole", stride.knee_pole),
        ("arms/elbow_pole", stride.arms.elbow_pole),
    ] {
        check_direction(value, &format!("{pointer}/{name}"), problems);
    }
}

fn check_crawl(crawl: &Crawl, pointer: &str, problems: &mut Problems) {
    for (name, value) in [
        ("wrist/pole", crawl.wrist.pole),
        ("ankle/pole", crawl.ankle.pole),
    ] {
        check_direction(value, &format!("{pointer}/{name}"), problems);
    }
}

fn check_direction(value: [f32; 3], pointer: &str, problems: &mut Problems) {
    if value.iter().map(|part| part * part).sum::<f32>() < 1e-6 {
        problems.add(pointer, "needs a direction, not zero");
    }
}

/// A table has points in increasing speed from 0, at most [`MAX_TABLE_POINTS`].
fn check_table(table: &SpeedTable, pointer: &str, problems: &mut Problems) {
    if table.is_empty() || table.len() > MAX_TABLE_POINTS {
        problems.add(
            pointer,
            format!("needs from 1 to {MAX_TABLE_POINTS} [speed, value] points"),
        );
        return;
    }
    let mut previous = None;
    for (index, [speed, value]) in table.iter().enumerate() {
        if !(speed.is_finite() && *speed >= 0. && value.is_finite()) {
            problems.add(
                format!("{pointer}/{index}"),
                "needs a speed of 0 or more and a finite value",
            );
        }
        if previous.is_some_and(|previous| *speed <= previous) {
            problems.add(
                format!("{pointer}/{index}"),
                "needs a higher speed than the point before it",
            );
        }
        previous = Some(*speed);
    }
}

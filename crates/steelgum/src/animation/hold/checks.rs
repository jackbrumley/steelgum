//! The rules of hold profiles and hold frames that their schemas cannot
//! state, and the check of frames against the profile that holds them.

use std::collections::BTreeSet;

use glam::Vec3;

use super::frames::{HandFrame, HandRole, HoldFrames};
use super::profile::HoldProfile;
use crate::identity::valid_label;
use crate::kinds::Problem;

/// How far from a right angle an item's palm and fingers may lie.
const SQUARE_TOLERANCE_DEGREES: f32 = 20.;
/// How far from 1 a unit direction's length may be.
const UNIT_TOLERANCE: f32 = 0.01;

#[derive(Default)]
struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, pointer: impl Into<String>, message: impl Into<String>) {
        self.0.push(Problem {
            pointer: pointer.into(),
            message: message.into(),
        });
    }

    /// Each ID is a stable label and appears once.
    fn ids<'a>(&mut self, list: &str, ids: impl Iterator<Item = &'a str>) {
        let mut seen = BTreeSet::new();
        for (index, id) in ids.enumerate() {
            let pointer = format!("/{list}/{index}/id");
            if !valid_label(id) {
                self.add(
                    &pointer,
                    "must be a stable ID: lowercase letters, digits, - and _",
                );
            }
            if !seen.insert(id) {
                self.add(pointer, format!("{id:?} appears twice"));
            }
        }
    }
}

pub(super) fn check_profile(profile: &HoldProfile) -> Vec<Problem> {
    let mut problems = Problems::default();
    problems.ids(
        "grasps",
        profile.grasps.iter().map(|grasp| grasp.id.as_str()),
    );
    problems.ids(
        "styles",
        profile.styles.iter().map(|style| style.id.as_str()),
    );
    if profile.grasp(&profile.open_grasp).is_none() {
        problems.add(
            "/open_grasp",
            format!("names no grasp in grasps: {:?}", profile.open_grasp),
        );
    }
    let [least, most] = profile.reach.bend_degrees;
    if !(-90. ..=180.).contains(&least) || !(-90. ..=180.).contains(&most) || least > most {
        problems.add(
            "/reach/bend_degrees",
            format!("must be a least and a most bend from -90 to 180, in order: {least}, {most}"),
        );
    }
    for (index, style) in profile.styles.iter().enumerate() {
        for (name, pole) in [
            ("primary", style.elbow_poles.primary),
            ("support", style.elbow_poles.support),
        ] {
            if pole.iter().map(|part| part * part).sum::<f32>() < 1e-6 {
                problems.add(
                    format!("/styles/{index}/elbow_poles/{name}"),
                    "needs a direction, not zero",
                );
            }
        }
    }
    problems.0
}

pub(super) fn check_frames(frames: &HoldFrames) -> Vec<Problem> {
    let mut problems = Problems::default();
    problems.ids("items", frames.items.iter().map(|item| item.id.as_str()));
    for (index, item) in frames.items.iter().enumerate() {
        let hands = [
            ("primary", Some(&item.primary)),
            ("support", item.support.as_ref()),
        ];
        for (name, hand) in hands {
            if let Some(hand) = hand {
                check_hand(hand, &format!("/items/{index}/{name}"), &mut problems);
            }
        }
        let mut digits = BTreeSet::new();
        for (at, contact) in item.contacts.iter().enumerate() {
            let pointer = format!("/items/{index}/contacts/{at}");
            if item.hand(contact.hand).is_none() {
                problems.add(
                    format!("{pointer}/hand"),
                    "names the support hand of an item held in one hand",
                );
            }
            if !digits.insert((contact.hand == HandRole::Primary, contact.digit)) {
                problems.add(
                    format!("{pointer}/digit"),
                    "gives this hand's digit a second contact",
                );
            }
        }
    }
    problems.0
}

fn check_hand(hand: &HandFrame, pointer: &str, problems: &mut Problems) {
    let [palm, fingers] = [hand.palm, hand.fingers].map(Vec3::from_array);
    for (name, direction) in [("palm", palm), ("fingers", fingers)] {
        if (direction.length() - 1.).abs() > UNIT_TOLERANCE {
            problems.add(format!("{pointer}/{name}"), "must be a unit direction");
        }
    }
    let square = SQUARE_TOLERANCE_DEGREES.to_radians().sin();
    if palm
        .normalize_or_zero()
        .dot(fingers.normalize_or_zero())
        .abs()
        > square
    {
        problems.add(
            format!("{pointer}/fingers"),
            format!("must lie within {SQUARE_TOLERANCE_DEGREES} degrees of square to the palm"),
        );
    }
}

/// Every grasp the frames name is one of the profile's.
pub fn check_grasps(profile: &HoldProfile, frames: &HoldFrames) -> Vec<Problem> {
    let mut problems = Problems::default();
    for (index, item) in frames.items.iter().enumerate() {
        let hands = [
            ("primary", Some(&item.primary)),
            ("support", item.support.as_ref()),
        ];
        for (name, hand) in hands {
            if let Some(hand) = hand.filter(|hand| profile.grasp(&hand.grasp).is_none()) {
                problems.add(
                    format!("/items/{index}/{name}/grasp"),
                    format!("names no grasp of the hold profile: {:?}", hand.grasp),
                );
            }
        }
    }
    problems.0
}

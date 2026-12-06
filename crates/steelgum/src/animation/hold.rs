//! Holding items: placing an item a body holds, and bringing the body's
//! arms, shoulders, head, hands and digits to it.
//!
//! Two registered kinds split the data. A `steelgum.hold-frames` document
//! ([`HoldFrames`]) says where each item is held, in the item's own model
//! space: its hand frames and their grasps, a brace point, a sight point
//! and digit contacts. A `steelgum.hold-profile` ([`HoldProfile`]) says how
//! one body holds anything: its primary side, hand size, named grasps,
//! where its eye sits, and hold styles, the posture presets for a held
//! item. [`hold`] changes a posed figure to hold an item and returns the
//! item's placement and the [`Detail`] the rig solver needs for hands,
//! digits and the face.

mod checks;
mod frames;
mod head;
mod place;
mod profile;

use glam::{Affine3A, Mat3, Vec3};

pub use checks::check_grasps;
pub use frames::{
    HOLD_FRAMES_KIND, HandFrame, HandRole, HoldFrames, ItemContact, ItemHold, MAX_CONTACTS,
    MAX_ITEMS,
};
pub use profile::{
    DigitReach, ElbowPoles, Eye, Grasp, HOLD_PROFILE_KIND, HandSize, HeadFit, HoldProfile,
    HoldStyle, MAX_PRESETS, Ready, Unbraced,
};

use super::figure::{Curl, Figure};
use super::retarget::{Contact, Detail, HandPose, Reach, hand_basis};

/// Whether a held item is aimed or carried.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HoldMode {
    /// Brought up along the aim, the eye on its sight line.
    Aim,
    /// Carried low: a braced item stays braced with its aim dropped, and
    /// an unbraced one is carried ahead of the chest.
    Ready,
}

/// What a body holds and how.
#[derive(Clone, Copy, Debug)]
pub struct HoldRequest<'a> {
    pub profile: &'a HoldProfile,
    pub style: &'a HoldStyle,
    pub item: &'a ItemHold,
    pub mode: HoldMode,
    /// The aim's turn left and lift, in degrees, in the figure's space.
    pub aim_degrees: [f32; 2],
}

/// A held item's placement.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    /// The item's model space in the figure's space.
    pub item: Affine3A,
    /// Where the dominant eye sights along the item, when aimed.
    pub eye: Option<Vec3>,
    /// Hands, digits and face for the rig solver.
    pub detail: Detail,
}

/// An item's hand frame names a grasp its body does not have.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("item {item:?} names the grasp {grasp:?}, which the hold profile does not have")]
pub struct UnknownGrasp {
    pub item: String,
    pub grasp: String,
}

/// Changes `figure` to hold the request's item, and returns where the
/// item is and how the hands, digits and face follow it.
pub fn hold(figure: &mut Figure, request: &HoldRequest<'_>) -> Result<Held, UnknownGrasp> {
    let HoldRequest {
        profile,
        style,
        item,
        mode,
        aim_degrees,
    } = *request;
    let placed = place::place(
        figure,
        profile,
        style,
        item,
        mode,
        aim_degrees.map(f32::to_radians),
    );
    let grasp = |name: &str| {
        profile
            .grasp(name)
            .map(|grasp| grasp.curl)
            .ok_or_else(|| UnknownGrasp {
                item: item.id.clone(),
                grasp: name.to_owned(),
            })
    };
    let open = grasp(&profile.open_grasp)?;
    let turn = Mat3::from(placed.item.matrix3);
    let hand = |frame: Option<&HandFrame>, role: HandRole| -> Result<HandPose, UnknownGrasp> {
        let Some(frame) = frame else {
            return Ok(open_hand(open));
        };
        let contacts = item
            .contacts
            .iter()
            .filter(|contact| contact.hand == role)
            .map(|contact| Contact {
                digit: contact.digit,
                at: placed.item.transform_point3(Vec3::from_array(contact.at)),
            })
            .collect();
        Ok(HandPose {
            frame: Some(hand_basis(
                turn * Vec3::from_array(frame.fingers),
                turn * Vec3::from_array(frame.palm),
            )),
            curl: grasp(&frame.grasp)?,
            contacts,
        })
    };
    let primary = hand(Some(&item.primary), HandRole::Primary)?;
    let support = hand(item.support.as_ref(), HandRole::Support)?;
    let mut hands = [support, primary];
    if profile.primary_side.index() == 0 {
        hands.swap(0, 1);
    }
    let reach = profile.reach;
    Ok(Held {
        item: placed.item,
        eye: placed.eye,
        detail: Detail {
            hands,
            face: Some(placed.axes.flat),
            reach: Reach {
                tip_share: reach.tip_share,
                passes: reach.passes,
                step_degrees: reach.step_degrees,
                bend_degrees: reach.bend_degrees,
                spread_degrees: reach.spread_degrees,
            },
        },
    })
}

fn open_hand(curl: Curl) -> HandPose {
    HandPose {
        frame: None,
        curl,
        contacts: Vec::new(),
    }
}

/// A hold profile by its `data_documents` ID or project path, loaded and
/// checked.
pub fn load_profile(root: &std::path::Path, name: &str) -> Result<HoldProfile, String> {
    super::load_document(root, name)
}

/// Hold frames by their `data_documents` ID or project path, loaded and
/// checked.
pub fn load_frames(root: &std::path::Path, name: &str) -> Result<HoldFrames, String> {
    super::load_document(root, name)
}

#[cfg(test)]
mod tests;

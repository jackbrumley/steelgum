//! The `steelgum.hold-frames` kind: where items are held.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::animation::figure::Digit;
use crate::kinds::{
    EngineKind, FileBase, KindContext, KindId, Location, Migration, NamedFile, Problem, Scope,
    TextLayout, Unheaded,
};

/// The registered kind ID, also written at the top of every hold frames
/// document.
pub const HOLD_FRAMES_KIND: KindId = KindId::new("steelgum.hold-frames");
const HOLD_FRAMES_VERSION: u32 = 1;
/// The most items one document may hold, and contacts one item may name.
pub const MAX_ITEMS: usize = 1024;
pub const MAX_CONTACTS: usize = 10;

/// Where items are held, each in its model's space: +X right, +Y up and
/// -Z ahead, the way the item points when aimed.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HoldFrames {
    /// Always `steelgum.hold-frames`.
    pub kind: String,
    pub version: u32,
    #[schemars(length(min = 1, max = MAX_ITEMS))]
    pub items: Vec<ItemHold>,
}

/// One item's hold frames.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemHold {
    #[schemars(length(min = 1, max = 64))]
    pub id: String,
    /// The item's project-relative model, drawn in the held hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<PathBuf>,
    /// The hand that holds the item, on the body's primary side.
    pub primary: HandFrame,
    /// The other hand, for an item held in both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub support: Option<HandFrame>,
    /// The point braced against the primary shoulder, such as a stock's
    /// butt. Without one the item is held out from the eye.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "crate::json_text::stored_f32::optional_array"
    )]
    pub brace: Option<[f32; 3]>,
    /// The point the eye sights along the item through.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub sight: [f32; 3],
    /// Points digits' tips rest on, such as a trigger under the index
    /// finger.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(length(max = MAX_CONTACTS))]
    pub contacts: Vec<ItemContact>,
}

/// A hand's place on an item.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HandFrame {
    /// The middle of the palm's contact patch.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub at: [f32; 3],
    /// The unit normal out of the palm.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub palm: [f32; 3],
    /// The unit direction the fingers point, wrist to knuckles.
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub fingers: [f32; 3],
    /// The hold profile's grasp the digits take.
    #[schemars(length(min = 1, max = 64))]
    pub grasp: String,
}

/// Which of an item's hands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HandRole {
    Primary,
    Support,
}

/// A digit's tip on a point of the item.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ItemContact {
    pub hand: HandRole,
    pub digit: Digit,
    #[serde(serialize_with = "crate::json_text::stored_f32::array")]
    pub at: [f32; 3],
}

impl HoldFrames {
    pub fn item(&self, id: &str) -> Option<&ItemHold> {
        self.items.iter().find(|item| item.id == id)
    }
}

impl ItemHold {
    pub fn hand(&self, role: HandRole) -> Option<&HandFrame> {
        match role {
            HandRole::Primary => Some(&self.primary),
            HandRole::Support => self.support.as_ref(),
        }
    }
}

impl EngineKind for HoldFrames {
    const ID: KindId = HOLD_FRAMES_KIND;
    const VERSION: u32 = HOLD_FRAMES_VERSION;
    const LABEL: &'static str = "Hold frames";
    const DESCRIPTION: &'static str = "Where items are held, in each item's model space (+X right, +Y up, -Z ahead): the primary and support hands' palm frames and grasps, an optional brace point, the sight point, and points digits rest on. A steelgum.hold-profile says how a body reaches them.";
    const LOCATION: Location = Location::Declared;
    const SCOPE: Scope = Scope::Authored;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Indented;

    fn migrations() -> Vec<Migration> {
        Vec::new()
    }

    fn check(&self, _context: &KindContext<'_>) -> Vec<Problem> {
        super::checks::check_frames(self)
    }

    fn named_files(&self) -> Vec<NamedFile> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let model = item.model.as_ref()?;
                Some(NamedFile::path(
                    format!("/items/{index}/model"),
                    model.clone(),
                    FileBase::Project,
                ))
            })
            .collect()
    }
}
